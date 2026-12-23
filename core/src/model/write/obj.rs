//! OBJ, with its materials and pictures beside it.

use super::{skin_png, text, Cargo, Mat, Names, Up, Written, FEW, STOPPED};
use crate::Px;
use std::fmt::Write;

pub fn write(c: &Cargo, name: &str, version: &str, ways: (Up, Up)) -> Result<Written, String> {
    let d = c.dress(FEW)?;
    let colored = !c.plain;
    let mut w = Written::default();
    // The file can't say which way is up, but thrivePaint finds it here when it opens it again.
    let mut out = format!("# thrivePaint {version}{}\n", if ways.1 == Up::Z { super::super::obj::Z_UP } else { "" }).into_bytes();
    let word = |m: u32| match d.mats[m as usize] {
        Mat::None => String::new(),
        Mat::One([r, g, b, _]) => format!("color_{r:02x}{g:02x}{b:02x}"),
        Mat::Corners => "colors_at_points".into(),
        Mat::Skin(l) => format!("picture_{}", l + 1),
        Mat::Atlas => "painted".into(),
    };
    let part = |v: u8| v as f32 / 255.0;
    if colored {
        let mut m = format!("# thrivePaint {version}\n");
        let mut beside = vec![];
        for (i, mat) in d.mats.iter().enumerate() {
            let k = if let Mat::One(c) = mat { *c } else { super::super::WHITE };
            let _ = write!(m, "\nnewmtl {}\nKd {} {} {}\n", word(i as u32), part(k[0]), part(k[1]), part(k[2]));
            let picture = match mat {
                Mat::Skin(l) => {
                    let (s, color) = c.skin(*l);
                    Some((format!("{name}_picture_{}.png", l + 1), skin_png(s, color)?))
                }
                Mat::Atlas => {
                    let a = d.atlas.as_ref().expect("made for it");
                    Some((format!("{name}_painted.png"), super::png(a.w, a.h, &a.px)?))
                }
                _ => None,
            };
            if let Some((n, png)) = picture {
                let _ = writeln!(m, "map_Kd {n}");
                beside.push((n, png));
            }
            if c.stop.on() {
                return Err(STOPPED.into());
            }
        }
        out.extend(format!("mtllib {name}.mtl\n").into_bytes());
        w.files = vec![(format!("{name}.mtl"), m.into_bytes())];
        w.files.extend(beside);
    }
    // Points with a color of their own are one for each color.
    let mut which: Vec<[u32; 3]> = vec![];
    if d.tints.is_empty() {
        out.extend(text(&c.points, |_, p, s| {
            let _ = writeln!(s, "v {} {} {}", p[0], p[1], p[2]);
        }));
    } else {
        let mut names: Names<(u32, Px)> = Names::new();
        which = c.faces.iter().zip(&d.tints).map(|(f, t)| {
            let p = c.corners(*f);
            std::array::from_fn(|i| names.of((p[i], t[i])))
        }).collect();
        out.extend(text(&names.all, |_, (p, t), s| {
            let p = c.points[*p as usize];
            let _ = writeln!(s, "v {} {} {} {} {} {}", p[0], p[1], p[2], part(t[0]), part(t[1]), part(t[2]));
        }));
    }
    let mut places: Vec<[u32; 3]> = vec![];
    if !d.uv.is_empty() {
        let mut names: Names<[u32; 2]> = Names::new();
        places = d.uv.iter().map(|t| t.map(|t| names.of(t.map(f32::to_bits)))).collect();
        out.extend(text(&names.all, |_, t, s| {
            let t = t.map(f32::from_bits);
            let _ = writeln!(s, "vt {} {}", t[0], t[1]);
        }));
    }
    let mut dirs: Vec<[u32; 3]> = vec![];
    if c.smooth {
        let mut names: Names<[i16; 3]> = Names::new();
        // Four digits are more than one can see.
        dirs = c.faces.iter().map(|f| c.dirs(*f, ways.0, ways.1).map(|n| names.of(n.map(|v| (v * 10_000.0).round() as i16)))).collect();
        out.extend(text(&names.all, |_, n, s| {
            let n = n.map(|v| v as f32 / 10_000.0);
            let _ = writeln!(s, "vn {} {} {}", n[0], n[1], n[2]);
        }));
    }
    for (name, r) in &c.parts {
        out.extend(format!("o {}\n", name.replace(['\n', '\r'], " ")).into_bytes());
        for (m, faces) in d.sorted(r.clone()) {
            if colored {
                out.extend(format!("usemtl {}\n", word(m)).into_bytes());
            }
            let placed = matches!(d.mats[m as usize], Mat::Skin(_) | Mat::Atlas);
            out.extend(text(&faces, |_, i, s| {
                let i = *i as usize;
                let p = if which.is_empty() { c.corners(c.faces[i]) } else { which[i] };
                s.push('f');
                for k in 0..3 {
                    let _ = match (placed, c.smooth) {
                        (true, true) => write!(s, " {}/{}/{}", p[k] + 1, places[i][k] + 1, dirs[i][k] + 1),
                        (true, false) => write!(s, " {}/{}", p[k] + 1, places[i][k] + 1),
                        (false, true) => write!(s, " {}//{}", p[k] + 1, dirs[i][k] + 1),
                        (false, false) => write!(s, " {}", p[k] + 1),
                    };
                }
                s.push('\n');
            }));
        }
        if c.stop.on() {
            return Err(STOPPED.into());
        }
    }
    w.files.insert(0, (format!("{name}.obj"), out));
    Ok(w)
}
