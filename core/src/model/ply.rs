//! PLY: points and faces with whatever the header says about them, as text or as numbers.

use super::{find, shade, whole, Look, Model, More, Px, Skin};
use crate::effect::Stop;
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Text,
    Little,
    Big,
}

struct Property {
    name: String,
    /// What its length is written as, if it is a list.
    list: Option<u8>,
    kind: u8,
}

struct Element {
    name: String,
    n: usize,
    all: Vec<Property>,
}

/// One letter for each kind of number; from '7' on they have a point.
fn kind(s: &str) -> Option<u8> {
    Some(match s {
        "char" | "int8" => b'1',
        "uchar" | "uint8" => b'2',
        "short" | "int16" => b'3',
        "ushort" | "uint16" => b'4',
        "int" | "int32" => b'5',
        "uint" | "uint32" => b'6',
        "float" | "float32" => b'7',
        "double" | "float64" => b'8',
        _ => return None,
    })
}

struct Numbers<'a> {
    d: &'a [u8],
    form: Form,
}

impl Numbers<'_> {
    fn next(&mut self, kind: u8) -> Option<f64> {
        if self.form == Form::Text {
            self.d = self.d.trim_ascii_start();
            let n = self.d.iter().position(|b| b.is_ascii_whitespace()).unwrap_or(self.d.len());
            let (w, rest) = self.d.split_at(n);
            self.d = rest;
            return std::str::from_utf8(w).ok()?.parse().ok();
        }
        let n = match kind { b'1' | b'2' => 1, b'3' | b'4' => 2, b'8' => 8, _ => 4 };
        let b = self.d.get(..n)?;
        self.d = &self.d[n..];
        let mut v = [0u8; 8];
        v[..n].copy_from_slice(b);
        if self.form == Form::Big {
            v[..n].reverse();
        }
        let four = [v[0], v[1], v[2], v[3]];
        Some(match kind {
            b'1' => v[0] as i8 as f64,
            b'2' => v[0] as f64,
            b'3' => i16::from_le_bytes([v[0], v[1]]) as f64,
            b'4' => u16::from_le_bytes([v[0], v[1]]) as f64,
            b'5' => i32::from_le_bytes(four) as f64,
            b'6' => u32::from_le_bytes(four) as f64,
            b'7' => f32::from_le_bytes(four) as f64,
            _ => f64::from_le_bytes(v),
        })
    }
}

/// Whole numbers go to 255, the others to 1.
fn part(v: f64, kind: u8) -> f32 {
    if kind >= b'7' { v as f32 } else if matches!(kind, b'3' | b'4') { v as f32 / 65535.0 } else { v as f32 / 255.0 }
}

pub fn read(d: &[u8], beside: Option<&Path>, stop: &Stop) -> Result<Model, String> {
    if !d.starts_with(b"ply") {
        return Err("this isn't a PLY file".into());
    }
    let end = b"end_header";
    let at = d.windows(end.len()).take(1 << 20).position(|w| w == end).ok_or("the file is damaged")?;
    let mut rest = &d[at + end.len()..];
    rest = rest.strip_prefix(b"\r").unwrap_or(rest);
    rest = rest.strip_prefix(b"\n").unwrap_or(rest);
    let (mut form, mut elements, mut skin) = (Form::Text, Vec::<Element>::new(), None);
    let mut m = Model::default();
    for line in d[..at].split(|b| *b == b'\n' || *b == b'\r') {
        let line = String::from_utf8_lossy(line);
        let w: Vec<&str> = line.split_whitespace().collect();
        match w[..] {
            ["format", f, ..] => form = match f { "ascii" => Form::Text, "binary_little_endian" => Form::Little, "binary_big_endian" => Form::Big, _ => return Err("the file is damaged".into()) },
            ["comment", "TextureFile", ..] => {
                let name = line.split_once("TextureFile").map_or("", |s| s.1.trim()).to_string();
                skin = find(beside, &name).and_then(|f| Skin::read(&f));
                if skin.is_none() {
                    m.missing.push(name);
                }
            }
            ["element", name, n, ..] => elements.push(Element { name: name.into(), n: whole(n.as_bytes()).and_then(|n| usize::try_from(n).ok()).ok_or("the file is damaged")?, all: vec![] }),
            ["property", "list", n, k, name, ..] => elements.last_mut().ok_or("the file is damaged")?.all.push(Property { name: name.into(), list: Some(kind(n).ok_or("the file is damaged")?), kind: kind(k).ok_or("the file is damaged")? }),
            ["property", k, name, ..] => elements.last_mut().ok_or("the file is damaged")?.all.push(Property { name: name.into(), list: None, kind: kind(k).ok_or("the file is damaged")? }),
            _ => {}
        }
    }
    m.looks.push(Look::default());
    let (mut colors, mut uv): (Vec<Px>, Vec<[f32; 2]>) = Default::default();
    let mut from = Numbers { d: rest, form };
    'all: for e in &elements {
        let has = |names: &[&str]| e.all.iter().any(|p| names.contains(&p.name.as_str()));
        let (tinted, placed) = (has(&["red", "r", "diffuse_red"]), has(&["s", "u", "texture_u"]));
        for i in 0..e.n {
            if i % 65536 == 0 && stop.on() {
                return Err("stopped".into());
            }
            let (mut p, mut c, mut t) = ([f32::NAN; 3], [1f32; 3], [0f32; 2]);
            let (mut corners, mut places) = (vec![], vec![]);
            for q in &e.all {
                if let Some(n) = q.list {
                    // Cut off: what was there so far is kept.
                    let Some(n) = from.next(n) else { break 'all };
                    for _ in 0..n.clamp(0.0, 1e6) as usize {
                        let Some(v) = from.next(q.kind) else { break 'all };
                        match q.name.as_str() {
                            "vertex_indices" | "vertex_index" => corners.push(if v >= 0.0 { v as u32 } else { u32::MAX }),
                            "texcoord" => places.push(v as f32),
                            _ => {}
                        }
                    }
                    continue;
                }
                let Some(v) = from.next(q.kind) else { break 'all };
                match q.name.as_str() {
                    "x" => p[0] = v as f32,
                    "y" => p[1] = v as f32,
                    "z" => p[2] = v as f32,
                    "red" | "r" | "diffuse_red" => c[0] = part(v, q.kind),
                    "green" | "g" | "diffuse_green" => c[1] = part(v, q.kind),
                    "blue" | "b" | "diffuse_blue" => c[2] = part(v, q.kind),
                    "s" | "u" | "texture_u" => t[0] = v as f32,
                    "t" | "v" | "texture_v" => t[1] = v as f32,
                    _ => {}
                }
            }
            match e.name.as_str() {
                "vertex" => {
                    m.points.push(p);
                    if tinted {
                        colors.push(shade(c));
                    }
                    if placed {
                        uv.push(t);
                    }
                }
                "face" if corners.len() >= 3 => {
                    let own = tinted.then(|| shade(c));
                    let of = |c: [usize; 3]| More {
                        tint: own.map(|o| [o; 3]).or_else(|| (!colors.is_empty()).then(|| c.map(|i| colors.get(corners[i] as usize).copied().unwrap_or(super::WHITE)))),
                        uv: if places.len() == 2 * corners.len() { Some(c.map(|i| [places[2 * i], places[2 * i + 1]])) } else { (!uv.is_empty()).then(|| c.map(|i| uv.get(corners[i] as usize).copied().unwrap_or_default())) },
                        normal: None,
                    };
                    m.polygon(&corners, 0, of);
                }
                _ => {}
            }
        }
    }
    if m.faces.is_empty() {
        return Err("there are only points in it, no surfaces".into());
    }
    if skin.is_some() || !m.tints.is_empty() {
        m.looks[0] = Look { color: Some(super::WHITE), skin };
    }
    Ok(m)
}
