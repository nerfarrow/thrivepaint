//! AMF: XML with the numbers as text between the tags, sometimes packed.

use super::{number, shade, xml, zip::Zip, Look, Model, More, Place, Px, P3};
use crate::effect::Stop;
use std::collections::HashMap;

#[derive(Default)]
struct Thing {
    points: Vec<P3>,
    colors: Vec<Option<Px>>,
    /// With the material and the color of the part they belong to.
    faces: Vec<([u32; 3], Option<String>, Option<Px>)>,
    color: Option<Px>,
}

pub fn read(d: &[u8], stop: &Stop) -> Result<Model, String> {
    let d = if Zip::is(d) {
        let z = Zip::open(d)?;
        let name = z.names().find(|n| n.to_ascii_lowercase().ends_with(".amf")).map(String::from).ok_or("there is no model in it")?;
        z.get(&name).ok_or("the file is damaged")?
    } else {
        d.to_vec()
    };
    let d = xml::utf8(d);
    let (mut things, mut order): (HashMap<String, Thing>, Vec<String>) = Default::default();
    let mut materials: HashMap<String, Px> = HashMap::new();
    // Which thing, how far moved, and how far turned.
    let mut placed: Vec<(String, [f64; 6])> = vec![];
    let mut now = Thing::default();
    let (mut id, mut material, mut volume, mut own) = (String::new(), None::<String>, None::<String>, None);
    let (mut p, mut c, mut f) = ([f32::NAN; 3], [0f32; 3], [u32::MAX; 3]);
    let mut inside: Vec<&[u8]> = vec![];
    let mut n = 0;
    for t in xml::tags(&d) {
        n += 1;
        if n % 65536 == 0 && stop.on() {
            return Err("stopped".into());
        }
        let text = t.text.trim_ascii();
        if t.opens {
            let num = || number(text);
            match t.name {
                b"object" => (now, id) = (Thing::default(), t.word("id").unwrap_or_default().into()),
                b"vertex" => (p, c) = ([f32::NAN; 3], [f32::NAN; 3]),
                b"color" => c = [0.0; 3],
                b"volume" => (volume, own) = (t.word("materialid").map(String::from), None),
                b"material" => material = t.word("id").map(String::from),
                b"triangle" => f = [u32::MAX; 3],
                b"x" => p[0] = num().unwrap_or(f32::NAN),
                b"y" => p[1] = num().unwrap_or(f32::NAN),
                b"z" => p[2] = num().unwrap_or(f32::NAN),
                b"r" => c[0] = num().unwrap_or(0.0),
                b"g" => c[1] = num().unwrap_or(0.0),
                b"b" => c[2] = num().unwrap_or(0.0),
                b"v1" | b"v2" | b"v3" if inside.last() == Some(&&b"triangle"[..]) => f[(t.name[1] - b'1') as usize] = std::str::from_utf8(text).ok().and_then(|s| s.parse().ok()).unwrap_or(u32::MAX),
                b"instance" => placed.push((t.word("objectid").unwrap_or_default().into(), [0.0; 6])),
                b"deltax" | b"deltay" | b"deltaz" | b"rx" | b"ry" | b"rz" => {
                    let k = (t.name[t.name.len() - 1] - b'x') as usize + if t.name[0] == b'r' { 3 } else { 0 };
                    placed.iter_mut().last().iter_mut().for_each(|i| i.1[k] = num().unwrap_or(0.0) as f64);
                }
                _ => {}
            }
            if !t.closes {
                inside.push(t.name);
            }
            continue;
        }
        inside.pop();
        match t.name {
            b"color" => {
                let is = Some(shade(c));
                match inside.last().copied() {
                    Some(b"object") => now.color = is,
                    Some(b"volume") => own = is,
                    Some(b"material") => drop(material.clone().map(|m| materials.insert(m, shade(c)))),
                    _ => {}
                }
            }
            b"vertex" => {
                now.points.push(p);
                now.colors.push(c.iter().all(|c| !c.is_nan()).then(|| shade(c)));
            }
            b"triangle" => now.faces.push((f, volume.clone().filter(|_| own.is_none()), own)),
            b"object" => {
                order.push(id.clone());
                things.insert(id.clone(), std::mem::take(&mut now));
            }
            _ => {}
        }
    }
    let mut m = Model { unit: unit(&d), ..Model::default() };
    let here = [0.0; 6];
    // Those that are never placed stand where they are.
    let all = placed.iter().map(|p| (&p.0, p.1)).chain(order.iter().filter(|o| !placed.iter().any(|p| p.0 == **o)).map(|o| (o, here)));
    let room = crate::files::memory() / 200;
    for (id, to) in all {
        let Some(t) = things.get(id) else { continue };
        if (m.faces.len() + t.faces.len()) as u64 > room {
            return Err("it has more in it than there is memory for".into());
        }
        let (place, first) = (place(to), m.points.len() as u32);
        m.points.extend(t.points.iter().map(|p| place.at(*p)));
        let mut looks: HashMap<(Option<&str>, Option<Px>), u32> = HashMap::new();
        for (f, material, own) in &t.faces {
            let look = *looks.entry((material.as_deref(), *own)).or_insert_with(|| {
                let color = own.or_else(|| materials.get(material.as_deref()?).copied()).or(t.color);
                m.look(Look { color, skin: None })
            });
            let corner = |i: usize| t.colors.get(f[i] as usize).copied().flatten();
            let tint = match (corner(0), corner(1), corner(2)) {
                (Some(a), Some(b), Some(c)) if own.is_none() && material.is_none() => Some([a, b, c]),
                _ => None,
            };
            if tint.is_some() {
                m.looks[look as usize].color.get_or_insert(super::WHITE);
            }
            m.face(f.map(|i| if i as usize >= t.points.len() { u32::MAX } else { i + first }), look, More { tint, ..More::default() });
        }
    }
    if m.faces.is_empty() {
        return Err("there are no surfaces in it".into());
    }
    Ok(m)
}

fn unit(d: &[u8]) -> &'static str {
    let word = xml::tags(d).find(|t| t.name == b"amf").and_then(|t| t.word("unit").map(str::to_ascii_lowercase));
    match word.as_deref() {
        Some("inch") => "in",
        Some("feet" | "foot") => "ft",
        Some("meter") => "m",
        Some("micron" | "micrometer") => "µm",
        _ => "mm",
    }
}

/// Turned round x, y and z, then moved.
fn place([x, y, z, rx, ry, rz]: [f64; 6]) -> Place {
    let ((sx, cx), (sy, cy), (sz, cz)) = (rx.to_radians().sin_cos(), ry.to_radians().sin_cos(), rz.to_radians().sin_cos());
    let a = Place([1.0, 0.0, 0.0, 0.0, cx, sx, 0.0, -sx, cx, 0.0, 0.0, 0.0]);
    let b = Place([cy, 0.0, -sy, 0.0, 1.0, 0.0, sy, 0.0, cy, 0.0, 0.0, 0.0]);
    let c = Place([cz, sz, 0.0, -sz, cz, 0.0, 0.0, 0.0, 1.0, x, y, z]);
    a.then(&b).then(&c)
}
