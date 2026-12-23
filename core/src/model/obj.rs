//! Wavefront OBJ, with the materials and pictures that lie beside it.

use super::{find, number, shade, whole, words, Look, Model, More, Px, Skin, Up, P3};
use crate::effect::Stop;
use std::{collections::HashMap, path::Path};

/// What thrivePaint writes behind its name in the first line.
pub const Z_UP: &str = ", Z is up";

pub fn read(d: &[u8], beside: Option<&Path>, stop: &Stop) -> Result<Model, String> {
    // What compilers leave behind ends with .obj as well.
    if d.iter().take(4000).any(|b| *b == 0) {
        return Err("this isn't a 3D model, but a part of a program that was being built".into());
    }
    // It doesn't say which way is up; most programs that write it mean y.
    let first = d[..d.len().min(100)].split(|b| *b == b'\n').next().unwrap_or_default();
    let up = if first.starts_with(b"# thrivePaint") && first.ends_with(Z_UP.as_bytes()) { Up::Z } else { Up::Y };
    let mut m = Model { looks: vec![Look::default()], up, ..Model::default() };
    let (mut uv, mut dirs, mut colors): (Vec<[f32; 2]>, Vec<P3>, Vec<Px>) = Default::default();
    let mut known: HashMap<Vec<u8>, u32> = HashMap::new();
    let mut look = 0;
    let (mut p, mut t, mut n): (Vec<u32>, Vec<i64>, Vec<i64>) = Default::default();
    let mut joined = vec![];
    for (i, line) in super::lines(d).enumerate() {
        if i % 65536 == 0 && stop.on() {
            return Err("stopped".into());
        }
        // A line can go on in the next one.
        if let Some(l) = line.strip_suffix(b"\\") {
            joined.extend_from_slice(l);
            joined.push(b' ');
            continue;
        }
        let long;
        let line = if joined.is_empty() { line } else {
            joined.extend_from_slice(line);
            long = std::mem::take(&mut joined);
            &long
        };
        let mut w = words(line);
        match w.next().unwrap_or_default() {
            b"v" => {
                let mut v = [f32::NAN; 7];
                let k = w.by_ref().take(7).filter_map(number).enumerate().map(|(i, x)| v[i] = x).count();
                m.points.push([v[0], v[1], v[2]]);
                if k >= 6 {
                    colors.resize(m.points.len() - 1, super::WHITE);
                    // Most write them from 0 to 1.
                    let c = [v[3], v[4], v[5]];
                    colors.push(if c.iter().any(|c| *c > 1.0) { shade(c.map(|c| c / 255.0)) } else { shade(c) });
                }
            }
            b"vt" => uv.push([w.next().and_then(number).unwrap_or(0.0), w.next().and_then(number).unwrap_or(0.0)]),
            b"vn" => dirs.push([(); 3].map(|_| w.next().and_then(number).unwrap_or(0.0))),
            b"f" => {
                (p.clear(), t.clear(), n.clear());
                for c in w {
                    let mut k = c.split(|b| *b == b'/').map(|x| whole(x).unwrap_or(0));
                    // Counted from 1, or back from the latest one.
                    let at = |i: i64, len: usize| if i < 0 { len as i64 + i } else { i - 1 };
                    p.push(u32::try_from(at(k.next().unwrap_or(0), m.points.len())).unwrap_or(u32::MAX));
                    t.push(at(k.next().unwrap_or(0), uv.len()));
                    n.push(at(k.next().unwrap_or(0), dirs.len()));
                }
                let tinted = !colors.is_empty();
                let more = |c: [usize; 3]| {
                    let all = |v: &[i64], len: usize| c.iter().all(|i| usize::try_from(v[*i]).is_ok_and(|i| i < len));
                    More {
                        uv: all(&t, uv.len()).then(|| c.map(|i| uv[t[i] as usize])),
                        tint: tinted.then(|| c.map(|i| colors.get(p[i] as usize).copied().unwrap_or(super::WHITE))),
                        normal: all(&n, dirs.len()).then(|| c.map(|i| dirs[n[i] as usize])),
                    }
                };
                if p.len() >= 3 {
                    m.polygon(&p, look, more);
                }
            }
            b"mtllib" => {
                let name = String::from_utf8_lossy(line[6..].trim_ascii()).into_owned();
                let file = find(beside, &name).or_else(|| name.split_whitespace().find_map(|n| find(beside, n)));
                match file {
                    Some(f) => materials(&f, beside, &mut m, &mut known),
                    None => m.missing.push(name),
                }
            }
            b"usemtl" => look = known.get(line[6..].trim_ascii()).copied().unwrap_or(0),
            _ => {}
        }
    }
    if m.faces.is_empty() {
        return Err(if m.points.is_empty() { "there is no 3D model in it" } else { "there are only points in it, no surfaces" }.into());
    }
    if !colors.is_empty() {
        m.looks.iter_mut().for_each(|l| l.color = l.color.or(Some(super::WHITE)));
    }
    Ok(m)
}

fn materials(d: &[u8], beside: Option<&Path>, m: &mut Model, known: &mut HashMap<Vec<u8>, u32>) {
    let mut now = None;
    let mut skins: HashMap<String, Option<std::sync::Arc<Skin>>> = HashMap::new();
    for line in super::lines(d) {
        let mut w = words(line);
        let what = w.next().unwrap_or_default().to_ascii_lowercase();
        if what == b"newmtl" {
            let at = m.look(Look::default());
            known.insert(line[6..].trim_ascii().to_vec(), at);
            now = Some(at as usize);
            continue;
        }
        let Some(at) = now else { continue };
        match &what[..] {
            b"kd" => {
                let c = [(); 3].map(|_| w.next().and_then(number).unwrap_or(0.0));
                m.looks[at].color = Some(shade(c));
            }
            b"map_kd" => {
                // Settings can stand before the name: a minus, a word, and numbers or on/off.
                let mut rest = line[6..].trim_ascii();
                while rest.starts_with(b"-") {
                    let mut skip = words(rest);
                    skip.next();
                    let mut end = rest.iter().position(|b| b.is_ascii_whitespace()).unwrap_or(rest.len());
                    for v in skip.take_while(|v| number(v).is_some() || [&b"on"[..], b"off"].contains(v)) {
                        end = v.as_ptr() as usize - rest.as_ptr() as usize + v.len();
                    }
                    rest = rest[end..].trim_ascii();
                }
                let name = String::from_utf8_lossy(rest).into_owned();
                let skin = skins.entry(name.clone()).or_insert_with(|| find(beside, &name).and_then(|f| Skin::read(&f))).clone();
                if skin.is_none() {
                    m.missing.push(name);
                }
                m.looks[at].skin = skin;
            }
            _ => {}
        }
    }
    // Black under a picture only means that nobody looked after it.
    for l in m.looks.iter_mut().filter(|l| l.skin.is_some()) {
        l.color = Some(l.color.filter(|c| c[..3] != [0; 3]).unwrap_or(super::WHITE));
    }
}
