//! 3MF: a ZIP with XML in it. Its colors are there twice: as they are, for programs that show them,
//! and as a few filaments, the way Bambu Studio and OrcaSlicer write down what was painted in them.

use super::{super::zip::zipped, cut, palette, skin_png, text, Cargo, Mat, Names, Written, STOPPED};
use crate::Px;
use std::fmt::Write;

const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const MATERIAL: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn xml(s: &str) -> String {
    s.chars().filter(|c| *c as u32 >= 32).fold(String::new(), |mut s, c| {
        match c {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' => s.push_str("&quot;"),
            c => s.push(c),
        }
        s
    })
}

fn hex(c: Px) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// The numbers of what stands in the file before the objects.
const COLORS: u32 = 1;

pub fn write(c: &Cargo, name: &str, version: &str, unit: &str, picture: &[u8]) -> Result<Written, String> {
    // Colors by themselves can be as many as they like here.
    let d = c.dress(usize::MAX)?;
    let wears = if c.plain { vec![] } else { c.wears() };
    let places = c.places(&wears)?;
    let filaments = if c.plain { vec![] } else { palette::of(c, &wears, &places, c.keep.filaments.clamp(1, 16) as usize) };
    let paint = if filaments.len() > 1 { cut::painted(c, &wears, &places, &filaments) } else { vec![] };
    drop(places);
    if c.stop.on() {
        return Err(STOPPED.into());
    }
    let unit = match unit {
        "in" => "inch",
        "ft" => "foot",
        "cm" => "centimeter",
        "m" => "meter",
        "µm" => "micron",
        _ => "millimeter",
    };
    let mut m = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"{unit}\" xml:lang=\"en-US\" xmlns=\"{CORE}\" xmlns:m=\"{MATERIAL}\">\n <metadata name=\"Application\">thrivePaint {version}</metadata>\n <metadata name=\"Title\">{}</metadata>\n <resources>\n", xml(name)).into_bytes();
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    // Single colors and those at corners all stand in one list.
    let mut named: Names<Px> = Names::new();
    let mut by: Vec<Option<(u32, [u32; 3])>> = vec![None; if c.plain { 0 } else { c.faces.len() }];
    for (i, b) in by.iter_mut().enumerate() {
        *b = match d.mats[d.of[i] as usize] {
            Mat::One(c) => Some((COLORS, [named.of(c); 3])),
            Mat::Corners => Some((COLORS, d.tints[i].map(|c| named.of(c)))),
            _ => None,
        };
    }
    if !named.all.is_empty() {
        m.extend(format!("  <m:colorgroup id=\"{COLORS}\">\n").into_bytes());
        m.extend(text(&named.all, |_, c, s| {
            let _ = writeln!(s, "   <m:color color=\"{}\"/>", hex(*c));
        }));
        m.extend(b"  </m:colorgroup>\n");
    }
    let mut next = COLORS + 1;
    for (n, mat) in d.mats.iter().enumerate() {
        let png = match mat {
            Mat::Skin(l) => {
                let (s, color) = c.skin(*l);
                skin_png(s, color)?
            }
            Mat::Atlas => {
                let a = d.atlas.as_ref().expect("made for it");
                super::png(a.w, a.h, &a.px)?
            }
            _ => continue,
        };
        let path = format!("3D/Textures/picture_{}.png", files.len() + 1);
        let (picture, group) = (next, next + 1);
        next += 2;
        m.extend(format!("  <m:texture2d id=\"{picture}\" path=\"/{path}\" contenttype=\"image/png\"/>\n  <m:texture2dgroup id=\"{group}\" texid=\"{picture}\">\n").into_bytes());
        let mut places: Names<[u32; 2]> = Names::new();
        for (i, b) in by.iter_mut().enumerate().filter(|(i, _)| d.of[*i] as usize == n) {
            *b = Some((group, d.uv[i].map(|t| places.of(t.map(f32::to_bits)))));
        }
        m.extend(text(&places.all, |_, t, s| {
            let t = t.map(f32::from_bits);
            let _ = writeln!(s, "   <m:tex2coord u=\"{}\" v=\"{}\"/>", t[0], t[1]);
        }));
        m.extend(b"  </m:texture2dgroup>\n");
        files.push((path, png));
        if c.stop.on() {
            return Err(STOPPED.into());
        }
    }
    // What a triangle without a color of its own has, which is none.
    let first = next;
    let mut to = vec![u32::MAX; c.points.len()];
    for (o, (name, r)) in c.parts.iter().enumerate() {
        // Each has its own points.
        let mut points: Vec<u32> = vec![];
        let faces: Vec<(u32, [u32; 3])> = r.clone().map(|i| (i as u32, c.corners(c.faces[i]).map(|p| {
            if to[p as usize] == u32::MAX {
                to[p as usize] = points.len() as u32;
                points.push(p);
            }
            to[p as usize]
        }))).collect();
        let like = by.get(r.start).copied().flatten().map_or(String::new(), |b| format!(" pid=\"{}\" pindex=\"{}\"", b.0, b.1[0]));
        m.extend(format!("  <object id=\"{}\" name=\"{}\" type=\"model\"{like}>\n   <mesh>\n    <vertices>\n", first + o as u32, xml(name)).into_bytes());
        m.extend(text(&points, |_, p, s| {
            let p = c.points[*p as usize];
            let _ = writeln!(s, "     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", p[0], p[1], p[2]);
        }));
        m.extend(b"    </vertices>\n    <triangles>\n");
        m.extend(text(&faces, |_, (i, t), s| {
            let _ = write!(s, "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"", t[0], t[1], t[2]);
            if let Some((g, [a, b, c])) = by.get(*i as usize).copied().flatten() {
                let _ = write!(s, " pid=\"{g}\" p1=\"{a}\"");
                if (b, c) != (a, a) {
                    let _ = write!(s, " p2=\"{b}\" p3=\"{c}\"");
                }
            }
            if let Some(p) = paint.get(*i as usize).filter(|p| !p.is_empty()) {
                let _ = write!(s, " paint_color=\"{p}\"");
            }
            s.push_str("/>\n");
        }));
        m.extend(b"    </triangles>\n   </mesh>\n  </object>\n");
        points.iter().for_each(|p| to[*p as usize] = u32::MAX);
    }
    m.extend(b" </resources>\n <build>\n");
    for o in 0..c.parts.len() as u32 {
        m.extend(format!("  <item objectid=\"{}\"/>\n", first + o).into_bytes());
    }
    m.extend(b" </build>\n</model>\n");
    let mut all = vec![
        ("[Content_Types].xml".to_string(), b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n <Default Extension=\"png\" ContentType=\"image/png\"/>\n</Types>\n".to_vec()),
        ("_rels/.rels".to_string(), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"{RELS}\">\n <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel-1\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n <Relationship Target=\"/Metadata/thumbnail.png\" Id=\"rel-2\" Type=\"{RELS}/metadata/thumbnail\"/>\n</Relationships>\n").into_bytes()),
        ("3D/3dmodel.model".to_string(), m),
    ];
    if !files.is_empty() {
        let rels: String = files.iter().enumerate().map(|(i, f)| format!(" <Relationship Target=\"/{}\" Id=\"rel-{}\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dtexture\"/>\n", f.0, i + 1)).collect();
        all.push(("3D/_rels/3dmodel.model.rels".into(), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"{RELS}\">\n{rels}</Relationships>\n").into_bytes()));
        all.extend(files);
    }
    all.push(("Metadata/thumbnail.png".into(), picture.to_vec()));
    if !filaments.is_empty() {
        let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n");
        for (o, (name, _)) in c.parts.iter().enumerate() {
            let _ = write!(s, "  <object id=\"{}\">\n    <metadata key=\"name\" value=\"{}\"/>\n    <metadata key=\"extruder\" value=\"1\"/>\n  </object>\n", first + o as u32, xml(name));
        }
        s.push_str("</config>\n");
        all.push(("Metadata/model_settings.config".into(), s.into_bytes()));
        // What color each of them is would have to stand among all settings of a printer: with a file that
        // has only that, OrcaSlicer loses the printer that was chosen. Without it, it adds as many as it needs.
    }
    Ok(Written { files: vec![(format!("{name}.3mf"), zipped(&all)?)], filaments, ..Written::default() })
}
