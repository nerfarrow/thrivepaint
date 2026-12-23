//! Saving a model: the triangles as they came, and the colors the way each kind of file can have
//! them. What is painted on it goes into a picture that is laid over it, into colors at its points,
//! or into the notes from which a slicer knows which filament goes where.

mod atlas;
mod cut;
mod glb;
mod obj;
mod palette;
mod ply;
mod stl;
mod threemf;

use super::{fill::Surface, figure::{Figure, GRAY}, solid::{large, Small, Solid}, Kind, Skin, Up, P3};
use crate::{effect::Stop, Px};
use rayon::prelude::*;
use std::{ops::Range, sync::Arc};

/// What can be set for it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Keep {
    /// Its colors, or only its shape.
    pub colors: bool,
    /// All that is in the file, not only the part that shows.
    pub whole: bool,
    /// 3MF: how many filaments a slicer may need for it.
    pub filaments: u8,
    /// How wide and high the picture that is laid over it gets at most.
    pub texture: u32,
    /// Which way is up in an OBJ.
    pub up: Up,
}

impl Default for Keep {
    fn default() -> Keep {
        Keep { colors: true, whole: false, filaments: 4, texture: 4096, up: Up::Y }
    }
}

/// What comes of it.
#[derive(Debug, Default)]
pub struct Written {
    /// The model itself comes first, then what lies beside it, with their names.
    pub files: Vec<(String, Vec<u8>)>,
    /// 3MF: which filaments a slicer uses.
    pub filaments: Vec<Px>,
    /// How many triangles are in it.
    pub triangles: usize,
}

impl Written {
    /// What stands in the files, read back the way anyone else reads them. `sliced`: with the colors that
    /// a slicer makes of a 3MF.
    pub fn back(&self, kind: Kind, sliced: bool, stop: &Stop) -> Result<Solid, String> {
        let (name, data) = self.files.first().ok_or("nothing was written")?;
        if kind == Kind::ThreeMf {
            return Solid::of(super::threemf::read_as(data, sliced.then_some(&self.filaments[..]), stop)?);
        }
        if self.files.len() == 1 && kind != Kind::Gltf {
            return Solid::of(super::read(data, kind, None, stop)?);
        }
        let dir = Folder::new().map_err(|e| e.to_string())?;
        for (name, data) in &self.files {
            std::fs::write(dir.0.join(name), data).map_err(|e| e.to_string())?;
        }
        super::open(&dir.0.join(name), stop)
    }
}

/// A folder for a moment, that only this user can look into.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> std::io::Result<Folder> {
        use std::os::unix::fs::DirBuilderExt;
        let mut last = None;
        for n in 0..100 {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.subsec_nanos());
            let dir = std::env::temp_dir().join(format!("thrivepaint-{}-{n}-{t:x}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Ok(Folder(dir)),
                Err(e) => last = Some(e),
            }
        }
        Err(last.expect("it was tried"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Kind {
    /// Those that can be written.
    pub const SAVES: [Kind; 5] = [Kind::ThreeMf, Kind::Stl, Kind::Obj, Kind::Ply, Kind::Gltf];

    /// Whether it can have colors.
    pub fn colors(self) -> bool {
        self != Kind::Stl
    }

    /// Whether it can have a picture laid over it.
    pub fn textures(self) -> bool {
        matches!(self, Kind::Obj | Kind::Gltf | Kind::ThreeMf)
    }
}

/// How a triangle gets its color.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Wear {
    One(Px),
    /// One at each corner.
    Corners([Px; 3]),
    /// The picture of that look, which is laid over it as it came.
    Skin(u32),
    /// A piece of a picture made for it.
    Sheet,
}

/// What is saved, with the numbers the file will have.
struct Cargo<'a> {
    on: &'a Surface<'a>,
    /// Those that are more than a line, part after part.
    faces: Vec<u32>,
    parts: Vec<(String, Range<usize>)>,
    points: Vec<P3>,
    /// Which of these a point of the model is.
    to: Vec<u32>,
    /// Its directions go the same way.
    turned: bool,
    /// Round where it was meant to be round.
    smooth: bool,
    /// Nothing has a color, or none is wanted.
    plain: bool,
    keep: Keep,
    stop: &'a Stop,
}

/// From z up to y up, or back with `y` already up.
fn turn(p: P3, from: Up, to: Up) -> P3 {
    match (from, to) {
        (Up::Z, Up::Y) => [p[0], p[2], -p[1]],
        (Up::Y, Up::Z) => [p[0], -p[2], p[1]],
        _ => p,
    }
}

/// How many millimeters that is.
fn mm(unit: &str) -> Option<f64> {
    Some(match unit {
        "mm" => 1.0,
        "cm" => 10.0,
        "m" => 1000.0,
        "in" => 25.4,
        "ft" => 304.8,
        "µm" => 0.001,
        _ => return None,
    })
}

const STOPPED: &str = "stopped";

impl Cargo<'_> {
    fn corners(&self, f: u32) -> [u32; 3] {
        self.on.solid.faces[f as usize].p.map(|i| self.to[i as usize])
    }

    fn dirs(&self, f: u32, from: Up, to: Up) -> [P3; 3] {
        self.on.solid.corners[f as usize].map(|n: Small| if self.turned { turn(large(n), from, to) } else { large(n) })
    }

    fn wear(&self, f: u32) -> Wear {
        let (s, i) = (self.on.solid, f as usize);
        if let Some(c) = self.on.even(i) {
            return Wear::One(c);
        }
        if self.on.paint.on(i) {
            return Wear::Sheet;
        }
        let skin = s.looks[s.faces[i].look as usize].skin.is_some() && !s.uv.is_empty();
        match (skin, s.tints.get(i).filter(|t| t.iter().any(|c| *c != super::WHITE))) {
            (true, Some(_)) => Wear::Sheet,
            (true, None) => Wear::Skin(s.faces[i].look),
            (false, Some(_)) => Wear::Corners([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|w| self.on.at(i, w))),
            (false, None) => Wear::One(self.on.at(i, [1.0 / 3.0; 3])),
        }
    }

    fn wears(&self) -> Vec<Wear> {
        self.faces.par_iter().map(|f| self.wear(*f)).collect()
    }

    /// The color of every place of those with more than one, and nothing for the others. All see-through
    /// where a place is beside the triangle.
    fn places(&self, wears: &[Wear]) -> Result<Vec<Vec<Px>>, String> {
        let all = self.faces.par_iter().zip(wears).map(|(f, w)| {
            if matches!(w, Wear::One(_)) || self.stop.on() {
                return vec![];
            }
            let (f, paint) = (*f as usize, self.on.paint);
            let range = paint.grid.sheet(f).range();
            range.enumerate().map(|(n, i)| paint.middle(f, n).map_or([0; 4], |w| self.on.with(f, w, paint.get(i)))).collect()
        }).collect();
        // Called off, some have none although they should.
        if self.stop.on() { Err(STOPPED.into()) } else { Ok(all) }
    }

    /// The picture of a look and its color.
    fn skin(&self, look: u32) -> (&Arc<Skin>, Px) {
        let l = &self.on.solid.looks[look as usize];
        (l.skin.as_ref().expect("only those that have one"), l.color.unwrap_or(super::WHITE))
    }
}

/// What lies on a triangle in those files that name it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Mat {
    /// Nothing is said about it.
    None,
    One(Px),
    Corners,
    Skin(u32),
    Atlas,
}

/// What lies on each triangle, and where on it.
struct Dress {
    mats: Vec<Mat>,
    /// Which of them each has.
    of: Vec<u32>,
    uv: Vec<[[f32; 2]; 3]>,
    /// The colors at the corners of those that have some.
    tints: Vec<[Px; 3]>,
    atlas: Option<atlas::Atlas>,
}

/// More single colors than that go into a picture.
const FEW: usize = 64;

impl Cargo<'_> {
    /// `few`: how many single colors may be named by themselves.
    fn dress(&self, few: usize) -> Result<Dress, String> {
        let n = self.faces.len();
        if self.plain {
            return Ok(Dress { mats: vec![Mat::None], of: vec![0; n], uv: vec![], tints: vec![], atlas: None });
        }
        let wears = self.wears();
        let mut flat: Vec<Px> = wears.par_iter().filter_map(|w| if let Wear::One(c) = w { Some(*c) } else { None }).collect();
        flat.par_sort_unstable();
        flat.dedup();
        let many = flat.len() > few;
        let mats_of: Vec<Mat> = wears.par_iter().map(|w| match *w {
            Wear::One(_) if many => Mat::Atlas,
            Wear::One(c) => Mat::One(c),
            Wear::Corners(_) => Mat::Corners,
            Wear::Skin(l) => Mat::Skin(l),
            Wear::Sheet => Mat::Atlas,
        }).collect();
        let mut mats: Vec<Mat> = vec![];
        let mut known = std::collections::HashMap::new();
        let mut last = (Mat::None, u32::MAX);
        let of = mats_of.iter().map(|m| {
            if last.1 == u32::MAX || last.0 != *m {
                last = (*m, *known.entry(*m).or_insert_with(|| {
                    mats.push(*m);
                    mats.len() as u32 - 1
                }));
            }
            last.1
        }).collect();
        let (mut uv, mut atlas) = (vec![], None);
        if mats.iter().any(|m| matches!(m, Mat::Skin(_) | Mat::Atlas)) {
            let sheets: Vec<u32> = self.faces.iter().zip(&wears).filter(|(_, w)| **w == Wear::Sheet).map(|(f, _)| *f).collect();
            let a = if mats.contains(&Mat::Atlas) { Some(atlas::of(self.on, &sheets, if many { &flat } else { &[] }, self.keep.texture, self.stop)?) } else { None };
            uv = self.faces.par_iter().zip(&wears).map(|(f, w)| match (w, &a) {
                (Wear::Skin(_), _) => self.on.solid.uv[*f as usize],
                (Wear::Sheet, Some(a)) => a.uv[sheets.binary_search(f).expect("it is one of them")],
                (Wear::One(c), Some(a)) if many => [a.flat[flat.binary_search(c).expect("it is one of them")]; 3],
                _ => [[0.0; 2]; 3],
            }).collect();
            atlas = a;
        }
        let tints = if mats.contains(&Mat::Corners) { wears.iter().map(|w| if let Wear::Corners(c) = w { *c } else { [super::WHITE; 3] }).collect() } else { vec![] };
        Ok(Dress { mats, of, uv, tints, atlas })
    }
}

impl Dress {
    /// The triangles of a part, sorted by what lies on them.
    fn sorted(&self, part: Range<usize>) -> Vec<(u32, Vec<u32>)> {
        let mut all: Vec<Vec<u32>> = vec![vec![]; self.mats.len()];
        part.for_each(|i| all[self.of[i] as usize].push(i as u32));
        all.into_iter().enumerate().filter(|(_, v)| !v.is_empty()).map(|(m, v)| (m as u32, v)).collect()
    }
}

/// Numbers for things that are the same, in the order in which they come.
struct Names<K> {
    of: std::collections::HashMap<K, u32>,
    all: Vec<K>,
}

impl<K: std::hash::Hash + Eq + Copy> Names<K> {
    fn new() -> Names<K> {
        Names { of: std::collections::HashMap::new(), all: vec![] }
    }

    fn of(&mut self, k: K) -> u32 {
        *self.of.entry(k).or_insert_with(|| {
            self.all.push(k);
            self.all.len() as u32 - 1
        })
    }
}

impl Figure {
    /// The model as a file, and what has to lie beside it. `name` is what it will be called, without its
    /// ending; `version` is what the file says it was written with.
    pub fn write(&self, kind: Kind, name: &str, version: &str, keep: &Keep, stop: &Stop) -> Result<Written, String> {
        let s = &*self.solid;
        let paint = self.sheets();
        let on = self.surface(&paint);
        let shown = if keep.whole { 0..s.faces.len() } else { self.faces() };
        let style = &self.pose.looks.style;
        // What stands in the file, and how many of its units one of the model's is.
        let (up, k) = match kind {
            Kind::Stl => (Up::Z, mm(s.unit).unwrap_or(1.0)),
            Kind::ThreeMf | Kind::Ply => (Up::Z, 1.0),
            Kind::Obj => (keep.up, 1.0),
            // It is always in meters. What comes from printing without saying so is in millimeters.
            Kind::Gltf => (Up::Y, mm(s.unit).or((self.pose.up == Up::Z).then_some(1.0)).map_or(1.0, |m| m / 1000.0)),
            _ => return Err("thrivePaint can't write this kind of model".into()),
        };
        let faces: Vec<u32> = shown.clone().into_par_iter().filter(|f| {
            let [a, b, c] = s.faces[*f].p;
            a != b && b != c && c != a
        }).map(|f| f as u32).collect();
        if faces.is_empty() {
            return Err("there are no surfaces in it".into());
        }
        // The parts it has a name for, and whatever is in none.
        let mut parts: Vec<(String, Range<usize>)> = vec![];
        let at = |f: usize| faces.partition_point(|g| (*g as usize) < f);
        let mut from = shown.start;
        let mut part = |name: &str, r: Range<usize>| {
            let r = at(r.start)..at(r.end);
            if !r.is_empty() {
                parts.push((name.into(), r));
            }
        };
        for g in &s.groups {
            let r = (g.faces.start as usize).max(from)..(g.faces.end as usize).min(shown.end);
            if !r.is_empty() {
                part(name, from..r.start);
                from = r.end;
                part(if self.pose.group.is_some() && !keep.whole { name } else { &g.name }, r);
            }
        }
        part(name, from..shown.end);
        let mut to = vec![u32::MAX; s.points.len()];
        faces.iter().flat_map(|f| s.faces[*f as usize].p).for_each(|i| to[i as usize] = 0);
        let mut n = 0;
        to.iter_mut().filter(|t| **t == 0).for_each(|t| (*t, n) = (n, n + 1));
        let points: Vec<P3> = s.points.iter().zip(&to).filter(|(_, t)| **t != u32::MAX).map(|(p, _)| {
            let p = turn(*p, self.pose.up, up);
            if k == 1.0 { p } else { p.map(|v| (v as f64 * k) as f32) }
        }).collect();
        // Gray is only what has no color looks like, as long as nobody chose it.
        let none = |f: &u32| !style.own_colors || s.looks[s.faces[*f as usize].look as usize].color.is_none();
        let plain = !keep.colors || !kind.colors() || self.paint.is_none() && style.color == GRAY && faces.par_iter().all(none);
        if stop.on() {
            return Err(STOPPED.into());
        }
        let c = Cargo { on: &on, faces, parts, points, to, turned: self.pose.up != up, smooth: style.smooth, plain, keep: *keep, stop };
        let (from, unit) = (self.pose.up, s.unit);
        let mut w = match kind {
            Kind::Stl => stl::write(&c, name),
            Kind::Obj => obj::write(&c, name, version, (from, up)),
            Kind::Ply => ply::write(&c, name, version),
            Kind::Gltf => glb::write(&c, name, version, (from, up)),
            _ => threemf::write(&c, name, version, unit, &self.small_picture()),
        }?;
        if stop.on() {
            return Err(STOPPED.into());
        }
        if w.triangles == 0 {
            w.triangles = c.faces.len();
        }
        Ok(w)
    }

    /// What it looks like from here, for those that show a small picture of a file.
    fn small_picture(&self) -> Vec<u8> {
        let (w, h) = (256, 256);
        let mut f = self.clone();
        f.fit((w, h));
        let drawn = f.draw((w, h), super::Detail::Fine, &Stop::default());
        drawn.map_or(vec![], |d| crate::files::png_bytes(w, h, &d.pixels(), None))
    }
}

/// Runs `f` over all of them in pieces, beside each other, and puts what it writes one after the other.
fn text<T: Sync>(all: &[T], f: impl Fn(usize, &T, &mut String) + Sync) -> Vec<u8> {
    let parts: Vec<String> = all.par_chunks(1 << 14).enumerate().map(|(c, part)| {
        let mut s = String::with_capacity(part.len() * 32);
        part.iter().enumerate().for_each(|(i, t)| f((c << 14) + i, t, &mut s));
        s
    }).collect();
    parts.concat().into_bytes()
}

/// Solid pixels as a PNG, quickly.
fn png(w: u32, h: u32, px: &[Px]) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    let holes = px.par_iter().any(|p| p[3] < 255);
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(if holes { png::ColorType::Rgba } else { png::ColorType::Rgb });
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    let n = if holes { 4 } else { 3 };
    let data: Vec<u8> = px.par_iter().flat_map_iter(|p| p.iter().copied().take(n)).collect();
    let mut to = e.write_header().map_err(|e| e.to_string())?;
    to.write_image_data(&data).map_err(|e| e.to_string())?;
    to.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// A picture that came with the model, with the color that goes over it.
fn skin_png(s: &Skin, color: Px) -> Result<Vec<u8>, String> {
    use super::see::{bright, dark};
    let (w, h, px) = &s.levels[0];
    if color[..3] == [255; 3] {
        return png(*w, *h, px);
    }
    let k = [bright(color[0]), bright(color[1]), bright(color[2])];
    let one: Vec<[u8; 3]> = (0..=255u8).map(|v| k.map(|k| dark(bright(v) * k))).collect();
    png(*w, *h, &px.par_iter().map(|p| [one[p[0] as usize][0], one[p[1] as usize][1], one[p[2] as usize][2], p[3]]).collect::<Vec<Px>>())
}
