//! glTF in one file (GLB): a list in JSON, and behind it all numbers and pictures.

use super::{super::see::bright, skin_png, Cargo, Mat, Names, Up, Written, FEW, STOPPED};
use crate::Px;
use rayon::prelude::*;
use std::fmt::Write;

/// The numbers, and the lists that say what they are.
#[derive(Default)]
struct Bin {
    d: Vec<u8>,
    views: Vec<String>,
    lists: Vec<String>,
}

impl Bin {
    fn view(&mut self, d: &[u8], target: u32) -> usize {
        // Everything begins at a whole four bytes.
        self.d.resize(self.d.len().next_multiple_of(4), 0);
        let target = if target > 0 { format!(",\"target\":{target}") } else { String::new() };
        self.views.push(format!("{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{}{target}}}", self.d.len(), d.len()));
        self.d.extend(d);
        self.views.len() - 1
    }

    /// `kind`: 5126 whole numbers with a point, 5125 without, 5123 half as long.
    fn list(&mut self, d: &[u8], n: usize, kind: u32, what: &str, more: &str) -> usize {
        let v = self.view(d, if what == "SCALAR" { 34963 } else { 34962 });
        self.lists.push(format!("{{\"bufferView\":{v},\"componentType\":{kind},\"count\":{n},\"type\":\"{what}\"{more}}}"));
        self.lists.len() - 1
    }
}

/// A word in quotes.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if (c as u32) < 32 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn floats<const N: usize>(all: impl IndexedParallelIterator<Item = [f32; N]>) -> Vec<u8> {
    all.flat_map_iter(|v| v.into_iter().flat_map(f32::to_le_bytes)).collect()
}

pub fn write(c: &Cargo, name: &str, version: &str, ways: (Up, Up)) -> Result<Written, String> {
    let d = c.dress(FEW)?;
    let mut bin = Bin::default();
    let (mut meshes, mut nodes) = (vec![], vec![]);
    for (name, r) in &c.parts {
        let mut pieces = vec![];
        for (m, faces) in d.sorted(r.clone()) {
            let mat = d.mats[m as usize];
            let (placed, tinted) = (matches!(mat, Mat::Skin(_) | Mat::Atlas), mat == Mat::Corners);
            type Corner = (u32, [i16; 3], [u32; 2], Px);
            let mut names: Names<Corner> = Names::new();
            let mut which: Vec<u32> = Vec::with_capacity(faces.len() * 3);
            for i in faces.iter().map(|i| *i as usize) {
                let p = c.corners(c.faces[i]);
                let n = if c.smooth { c.dirs(c.faces[i], ways.0, ways.1).map(|n| n.map(|v| (v * 32767.0) as i16)) } else { [[0; 3]; 3] };
                for k in 0..3 {
                    let uv = if placed { d.uv[i][k].map(f32::to_bits) } else { [0; 2] };
                    which.push(names.of((p[k], n[k], uv, if tinted { d.tints[i][k] } else { [0; 4] })));
                }
            }
            let all = names.all;
            let at = |v: &Corner| c.points[v.0 as usize];
            let (lo, hi) = all.iter().map(at).fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))));
            let three = |p: [f32; 3]| format!("[{},{},{}]", p[0], p[1], p[2]);
            let mut s = format!("{{\"attributes\":{{\"POSITION\":{}", bin.list(&floats(all.par_iter().map(at)), all.len(), 5126, "VEC3", &format!(",\"min\":{},\"max\":{}", three(lo), three(hi))));
            if c.smooth {
                // They have to be as long as 1, or the file is wrong.
                let dir = |v: &Corner| {
                    let n = super::super::solid::unit(v.1.map(|v| v as f32));
                    if n == [0.0; 3] { [0.0, 1.0, 0.0] } else { n }
                };
                let _ = write!(s, ",\"NORMAL\":{}", bin.list(&floats(all.par_iter().map(dir)), all.len(), 5126, "VEC3", ""));
            }
            if placed {
                // Here it is counted from above.
                let place = |v: &Corner| [f32::from_bits(v.2[0]), 1.0 - f32::from_bits(v.2[1])];
                let _ = write!(s, ",\"TEXCOORD_0\":{}", bin.list(&floats(all.par_iter().map(place)), all.len(), 5126, "VEC2", ""));
            }
            if tinted {
                let light: Vec<u8> = all.par_iter().flat_map_iter(|v| [v.3[0], v.3[1], v.3[2]].map(|v| (bright(v) * 65535.0).round() as u16).into_iter().chain([65535]).flat_map(u16::to_le_bytes)).collect();
                let _ = write!(s, ",\"COLOR_0\":{}", bin.list(&light, all.len(), 5123, "VEC4", ",\"normalized\":true"));
            }
            let order: Vec<u8> = which.par_iter().flat_map_iter(|i| i.to_le_bytes()).collect();
            let _ = write!(s, "}},\"indices\":{}", bin.list(&order, which.len(), 5125, "SCALAR", ""));
            if mat != Mat::None {
                let _ = write!(s, ",\"material\":{m}");
            }
            s.push('}');
            pieces.push(s);
            if c.stop.on() {
                return Err(STOPPED.into());
            }
        }
        nodes.push(format!("{{\"mesh\":{},\"name\":{}}}", meshes.len(), quoted(name)));
        meshes.push(format!("{{\"name\":{},\"primitives\":[{}]}}", quoted(name), pieces.join(",")));
    }
    let (mut materials, mut textures, mut images) = (vec![], vec![], vec![]);
    for m in d.mats.iter().filter(|m| **m != Mat::None) {
        let picture = match m {
            Mat::Skin(l) => {
                let (s, color) = c.skin(*l);
                Some((skin_png(s, color)?, s.holes))
            }
            Mat::Atlas => {
                let a = d.atlas.as_ref().expect("made for it");
                Some((super::png(a.w, a.h, &a.px)?, false))
            }
            _ => None,
        };
        let (mut color, mut more) = (String::new(), "");
        if let Mat::One(c) = m {
            let k = |i: usize| bright(c[i]);
            color = format!("\"baseColorFactor\":[{},{},{},1],", k(0), k(1), k(2));
        }
        if let Some((png, holes)) = picture {
            color = format!("\"baseColorTexture\":{{\"index\":{}}},", textures.len());
            more = if holes { ",\"alphaMode\":\"MASK\"" } else { "" };
            // What a triangle has of the painted one ends at its edge: smaller copies would mix them.
            textures.push(format!("{{\"sampler\":{},\"source\":{}}}", (*m == Mat::Atlas) as u8, images.len()));
            images.push(format!("{{\"bufferView\":{},\"mimeType\":\"image/png\"}}", bin.view(&png, 0)));
        }
        materials.push(format!("{{\"pbrMetallicRoughness\":{{{color}\"metallicFactor\":0,\"roughnessFactor\":0.8}},\"doubleSided\":true{more}}}"));
    }
    let mut json = format!("{{\"asset\":{{\"version\":\"2.0\",\"generator\":{}}},\"scene\":0,\"scenes\":[{{\"name\":{},\"nodes\":[{}]}}]", quoted(&format!("thrivePaint {version}")), quoted(name), (0..nodes.len()).map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    bin.d.resize(bin.d.len().next_multiple_of(4), 0);
    for (what, all) in [("nodes", &nodes), ("meshes", &meshes), ("materials", &materials), ("textures", &textures), ("images", &images), ("bufferViews", &bin.views), ("accessors", &bin.lists)] {
        if !all.is_empty() {
            let _ = write!(json, ",\"{what}\":[{}]", all.join(","));
        }
    }
    if !textures.is_empty() {
        json.push_str(",\"samplers\":[{\"magFilter\":9729,\"minFilter\":9987},{\"magFilter\":9729,\"minFilter\":9729}]");
    }
    let _ = write!(json, ",\"buffers\":[{{\"byteLength\":{}}}]}}", bin.d.len());
    while json.len() % 4 > 0 {
        json.push(' ');
    }
    let all = 12 + 8 + json.len() + 8 + bin.d.len();
    let long = |n: usize| u32::try_from(n).map(u32::to_le_bytes).map_err(|_| "it has too much in it for a GLB".to_string());
    let mut out = Vec::with_capacity(all);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend(long(all)?);
    out.extend(long(json.len())?);
    out.extend(b"JSON");
    out.extend(json.as_bytes());
    out.extend(long(bin.d.len())?);
    out.extend(b"BIN\0");
    out.extend(bin.d);
    Ok(Written { files: vec![(format!("{name}.glb"), out)], ..Written::default() })
}
