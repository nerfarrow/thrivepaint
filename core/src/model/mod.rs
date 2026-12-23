//! 3D models: read from a file, turned to the angle that is wanted, and drawn as a picture.
//!
//! STL, OBJ, 3MF, PLY, OFF and AMF are read here. The rest (STEP, glTF, FBX, ...) comes from two
//! small programs of their own around the libraries that know them, see `beside`.

mod amf;
mod beside;
#[cfg(feature = "gpu")]
mod card;
pub mod figure;
mod fill;
mod front;
mod obj;
mod off;
pub mod paint;
mod ply;
pub mod sculpt;
pub mod see;
pub mod shape;
mod solid;
mod stl;
mod threemf;
pub mod write;
mod xml;
mod zip;

#[cfg(test)]
mod tests;

pub use figure::{Detail, Drawn, Figure, Looks, Pose, Screen, Shot};
pub use fill::Spread;
pub use front::Front;
pub use sculpt::Sculptor;
pub use solid::Solid;
pub use write::{Keep, Written};

use crate::{effect::Stop, files, Px};
use std::{ops::Range, path::Path, sync::Arc};

pub type P3 = [f32; 3];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Stl,
    Obj,
    ThreeMf,
    Ply,
    Off,
    Amf,
    Step,
    Iges,
    Gltf,
    Fbx,
    Collada,
    Max3ds,
    Blender,
    Vrml,
}

impl Kind {
    pub const ALL: [Kind; 14] = [Kind::Stl, Kind::Obj, Kind::ThreeMf, Kind::Ply, Kind::Off, Kind::Amf, Kind::Step, Kind::Iges, Kind::Gltf, Kind::Fbx, Kind::Collada, Kind::Max3ds, Kind::Blender, Kind::Vrml];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Stl => "STL",
            Kind::Obj => "Wavefront OBJ",
            Kind::ThreeMf => "3MF",
            Kind::Ply => "PLY",
            Kind::Off => "OFF",
            Kind::Amf => "AMF",
            Kind::Step => "STEP",
            Kind::Iges => "IGES",
            Kind::Gltf => "glTF",
            Kind::Fbx => "FBX",
            Kind::Collada => "Collada",
            Kind::Max3ds => "3D Studio",
            Kind::Blender => "Blender",
            Kind::Vrml => "VRML",
        }
    }

    pub fn endings(self) -> &'static [&'static str] {
        match self {
            Kind::Stl => &["stl"],
            Kind::Obj => &["obj"],
            Kind::ThreeMf => &["3mf"],
            Kind::Ply => &["ply"],
            Kind::Off => &["off"],
            Kind::Amf => &["amf"],
            Kind::Step => &["step", "stp"],
            Kind::Iges => &["iges", "igs"],
            Kind::Gltf => &["glb", "gltf"],
            Kind::Fbx => &["fbx"],
            Kind::Collada => &["dae"],
            Kind::Max3ds => &["3ds"],
            Kind::Blender => &["blend"],
            Kind::Vrml => &["wrl"],
        }
    }

    /// These have so little to tell them by that the name decides.
    pub fn of_name(path: &Path) -> Option<Kind> {
        let end = path.extension()?.to_str()?.to_ascii_lowercase();
        Kind::ALL.into_iter().find(|k| k.endings().contains(&end.as_str()))
    }
}

/// Which way is up in the file. What comes from printing and construction has Z up, what comes
/// from games and film has Y.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Up {
    #[default]
    Z,
    Y,
}

/// A picture that is laid over a model, with smaller and smaller copies for seeing it from far.
pub struct Skin {
    levels: Vec<(u32, u32, Vec<Px>)>,
    /// Somewhere nothing is there at all.
    holes: bool,
}

impl Skin {
    fn new(w: u32, h: u32, px: Vec<Px>) -> Skin {
        let holes = px.iter().any(|p| p[3] < 128);
        let mut levels = vec![(w, h, px)];
        while let Some((w, h, px)) = levels.last().filter(|l| l.0 > 1 || l.1 > 1) {
            let (w2, h2) = ((w / 2).max(1), (h / 2).max(1));
            let at = |x: u32, y: u32| px[(y.min(h - 1) * w + x.min(w - 1)) as usize];
            let small = (0..h2).flat_map(|y| (0..w2).map(move |x| (x * 2, y * 2))).map(|(x, y)| {
                let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
                std::array::from_fn(|i| (four.iter().map(|p| p[i] as u32).sum::<u32>() / 4) as u8)
            });
            let small = small.collect();
            levels.push((w2, h2, small));
        }
        Skin { levels, holes }
    }

    fn read(data: &[u8]) -> Option<Arc<Skin>> {
        let d = files::read(data).ok()?.doc;
        Some(Arc::new(Skin::new(d.w, d.h, d.flat().to_pixels())))
    }

    /// How many of its pixels lie on a triangle with these corners, twice over.
    fn places(&self, uv: &[[f32; 2]; 3]) -> f32 {
        ((uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1]) - (uv[1][1] - uv[0][1]) * (uv[2][0] - uv[0][0])).abs() * (self.levels[0].0 * self.levels[0].1) as f32
    }

    /// `u` goes right and `v` up, and beyond 1 it starts again. `level` is how often it is halved.
    fn at(&self, u: f32, v: f32, level: f32) -> Px {
        let (w, h, px) = &self.levels[(level.max(0.0) as usize).min(self.levels.len() - 1)];
        let (x, y) = ((u - u.floor()) * *w as f32 - 0.5, (1.0 - (v - v.floor())) * *h as f32 - 0.5);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let (x0, y0) = ((x.floor() as i64).rem_euclid(*w as i64) as u32, (y.floor() as i64).rem_euclid(*h as i64) as u32);
        let (x1, y1) = ((x0 + 1) % w, (y0 + 1) % h);
        let at = |x: u32, y: u32| px[(y * w + x) as usize];
        let four = [(at(x0, y0), (1.0 - fx) * (1.0 - fy)), (at(x1, y0), fx * (1.0 - fy)), (at(x0, y1), (1.0 - fx) * fy), (at(x1, y1), fx * fy)];
        std::array::from_fn(|i| four.iter().map(|(p, k)| p[i] as f32 * k).sum::<f32>().round() as u8)
    }
}

/// What a face looks like. Without a color it has the one that is chosen for the model.
#[derive(Clone, Default)]
pub struct Look {
    pub color: Option<Px>,
    pub skin: Option<Arc<Skin>>,
}

#[derive(Clone, Copy)]
pub struct Face {
    pub p: [u32; 3],
    pub look: u32,
}

/// A part of the file that can be shown alone.
pub struct Group {
    pub name: String,
    pub faces: Range<u32>,
}

/// What came out of a file, before it is made ready for drawing.
#[derive(Default)]
pub struct Model {
    points: Vec<P3>,
    faces: Vec<Face>,
    /// These are as long as `faces`, or empty: places on the skin, colors and directions at the corners.
    uv: Vec<[[f32; 2]; 3]>,
    tints: Vec<[Px; 3]>,
    normals: Vec<[P3; 3]>,
    looks: Vec<Look>,
    groups: Vec<Group>,
    up: Up,
    /// What its numbers are in, where the file says so.
    pub unit: &'static str,
    /// A picture it names isn't there.
    missing: Vec<String>,
}

/// What can be known about one face besides where it is.
#[derive(Clone, Copy, Default)]
struct More {
    uv: Option<[[f32; 2]; 3]>,
    tint: Option<[Px; 3]>,
    normal: Option<[P3; 3]>,
}

const WHITE: Px = [255; 4];

impl Model {
    fn look(&mut self, l: Look) -> u32 {
        self.looks.push(l);
        self.looks.len() as u32 - 1
    }

    fn face(&mut self, p: [u32; 3], look: u32, m: More) {
        fn put<T: Copy>(to: &mut Vec<T>, n: usize, v: Option<T>, none: T) {
            if v.is_some() || !to.is_empty() {
                to.resize(n, none);
                to.push(v.unwrap_or(none));
            }
        }
        let n = self.faces.len();
        put(&mut self.uv, n, m.uv, [[0.0; 2]; 3]);
        put(&mut self.tints, n, m.tint, [WHITE; 3]);
        put(&mut self.normals, n, m.normal, [[0.0; 3]; 3]);
        self.faces.push(Face { p, look });
    }

    /// A face with any number of corners, as triangles.
    fn polygon(&mut self, p: &[u32], look: u32, more: impl Fn([usize; 3]) -> More) {
        for t in triangles(p, &self.points) {
            self.face(t.map(|i| p[i]), look, more(t));
        }
    }
}

/// Cuts a face with any number of corners into triangles; what comes out are numbers of corners.
fn triangles(p: &[u32], points: &[P3]) -> Vec<[usize; 3]> {
    let n = p.len();
    let fan = || (1..n.max(2) - 1).map(|i| [0, i, i + 1]).collect();
    if n < 4 || n > 4000 || p.iter().any(|i| *i as usize >= points.len()) {
        return fan();
    }
    let at = |i: usize| points[p[i] as usize];
    // Which way it faces; then seen from there, flat.
    let mut dir = [0f64; 3];
    for i in 0..n {
        let (a, b) = (at(i), at((i + 1) % n));
        for k in 0..3 {
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            dir[k] += (a[u] as f64 - b[u] as f64) * (a[v] as f64 + b[v] as f64);
        }
    }
    let k = (0..3).max_by(|a, b| dir[*a].abs().total_cmp(&dir[*b].abs())).expect("three");
    let (u, v, sign) = ((k + 1) % 3, (k + 2) % 3, if dir[k] < 0.0 { -1.0 } else { 1.0 });
    let flat: Vec<[f64; 2]> = (0..n).map(|i| [at(i)[u] as f64, at(i)[v] as f64 * sign]).map(|[x, y]| [x, y]).collect();
    let turn = |a: usize, b: usize, c: usize| (flat[b][0] - flat[a][0]) * (flat[c][1] - flat[a][1]) - (flat[b][1] - flat[a][1]) * (flat[c][0] - flat[a][0]);
    let side = if sign < 0.0 { -1.0 } else { 1.0 };
    let turn = |a, b, c| turn(a, b, c) * side * sign;
    if (0..n).all(|i| turn(i, (i + 1) % n, (i + 2) % n) >= 0.0) {
        return fan();
    }
    // Not bulging everywhere: cut off one ear after the other.
    let mut left: Vec<usize> = (0..n).collect();
    let mut out = vec![];
    while left.len() > 3 {
        let m = left.len();
        let ear = (0..m).find(|i| {
            let (a, b, c) = (left[(i + m - 1) % m], left[*i], left[(i + 1) % m]);
            turn(a, b, c) > 0.0 && left.iter().all(|q| [a, b, c].contains(q) || turn(a, b, *q) < 0.0 || turn(b, c, *q) < 0.0 || turn(c, a, *q) < 0.0)
        });
        let i = ear.unwrap_or(0);
        out.push([left[(i + m - 1) % m], left[i], left[(i + 1) % m]]);
        left.remove(i);
    }
    out.push([left[0], left[1], left[2]]);
    out
}

/// Reads a model and makes it ready for drawing.
pub fn open(path: &Path, stop: &Stop) -> Result<Solid, String> {
    let kind = Kind::of_name(path).ok_or("thrivePaint doesn't know this kind of model")?;
    let m = match kind {
        Kind::Stl | Kind::Obj | Kind::ThreeMf | Kind::Ply | Kind::Off | Kind::Amf => {
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            read(&data, kind, path.parent(), stop)?
        }
        _ => beside::read(path, kind, stop)?,
    };
    if stop.on() {
        return Err("stopped".into());
    }
    Solid::of(m)
}

/// `beside` is the folder in which the pictures and materials it names are looked for.
fn read(data: &[u8], kind: Kind, beside: Option<&Path>, stop: &Stop) -> Result<Model, String> {
    match kind {
        Kind::Stl => stl::read(data, stop),
        Kind::Obj => obj::read(data, beside, stop),
        Kind::ThreeMf => threemf::read(data, stop),
        Kind::Ply => ply::read(data, beside, stop),
        Kind::Off => off::read(data, stop),
        Kind::Amf => amf::read(data, stop),
        _ => Err("another program reads these".into()),
    }
}

/// Looks for a file that a model names. The name can be a whole path on the computer where it was
/// made; what counts is the last part, beside the model or in a folder of that name there.
fn find(beside: Option<&Path>, name: &str) -> Option<Vec<u8>> {
    let dir = beside?;
    let name = name.trim().trim_matches('"').replace('\\', "/");
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
    let last = *parts.last()?;
    let mut tries = vec![parts.clone(), vec![last], parts[parts.len().saturating_sub(2)..].to_vec()];
    tries.extend(["textures", "tex", "images", "maps"].map(|d| vec![d, last]));
    tries.iter().find_map(|t| there(dir, t)).and_then(|p| std::fs::read(p).ok())
}

/// A file below a folder, also where it was written on a system that doesn't tell large letters from small ones.
fn there(dir: &Path, parts: &[&str]) -> Option<std::path::PathBuf> {
    let Some((first, rest)) = parts.split_first() else {
        return dir.is_file().then(|| dir.to_path_buf());
    };
    there(&dir.join(first), rest).or_else(|| {
        let same = |e: &std::fs::DirEntry| e.file_name().to_str().is_some_and(|n| n != *first && n.to_lowercase() == first.to_lowercase());
        std::fs::read_dir(dir).ok()?.flatten().filter(same).find_map(|e| there(&e.path(), rest))
    })
}

/// The words of a file that is text, one line after the other, without what stands behind `#`.
fn lines(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    data.split(|b| *b == b'\n' || *b == b'\r').map(|l| l.split(|b| *b == b'#').next().unwrap_or_default().trim_ascii()).filter(|l| !l.is_empty())
}

fn words(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|b| b.is_ascii_whitespace() || *b == b',').filter(|w| !w.is_empty())
}

fn number(w: &[u8]) -> Option<f32> {
    std::str::from_utf8(w).ok()?.parse().ok()
}

fn whole(w: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(w).ok()?;
    s.parse().ok().or_else(|| s.parse::<f64>().ok().map(|v| v as i64))
}

/// From 0 to 1, as it is shown on a screen.
fn shade(c: [f32; 3]) -> Px {
    let one = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [one(c[0]), one(c[1]), one(c[2]), 255]
}

/// `#RRGGBB`, with or without how much it covers.
fn hex(s: &str) -> Option<Px> {
    let s = s.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(s.get(..6)?, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255])
}

/// Four rows and three columns, as 3MF writes it: points are rows before it.
#[derive(Clone, Copy)]
struct Place([f64; 12]);

impl Place {
    const HERE: Place = Place([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);

    fn at(&self, p: P3) -> P3 {
        let (m, p) = (&self.0, p.map(|v| v as f64));
        std::array::from_fn(|i| (p[0] * m[i] + p[1] * m[3 + i] + p[2] * m[6 + i] + m[9 + i]) as f32)
    }

    /// First this one, then `o`.
    fn then(&self, o: &Place) -> Place {
        let (a, b) = (&self.0, &o.0);
        Place(std::array::from_fn(|k| {
            let (r, c) = (k / 3, k % 3);
            (0..3).map(|i| a[r * 3 + i] * b[i * 3 + c]).sum::<f64>() + if r == 3 { b[9 + c] } else { 0.0 }
        }))
    }
}

