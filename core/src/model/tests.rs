use super::{see::{draw, Eye, Style, VIEWS}, *};

const GREY: Px = [200, 200, 200, 255];
const RED: Px = [255, 0, 0, 255];
const BLUE: Px = [0, 0, 255, 255];

fn made(data: &[u8], kind: Kind) -> Result<Solid, String> {
    read(data, kind, None, &Stop::default()).and_then(Solid::of)
}

fn eye(turn: f32, tilt: f32) -> Eye {
    Eye { turn, tilt, roll: 0.0, lamp: 0.0, mirror: false, up: Up::Z, perspective: false, zoom: 1.0, shift: (0.0, 0.0) }
}

const PLAIN: Style = Style { color: GREY, own_colors: true, smooth: true, outline: 0.0 };

fn seen(s: &Solid, mut e: Eye, style: Style, (w, h): (u32, u32)) -> Vec<Px> {
    let p = s.part(None);
    e.up = s.up;
    e.fit(s, &p, (w as f32, h as f32));
    draw(s, &p, &e, &style, (w, h), 3, &Stop::default()).unwrap()
}

/// What color there is most of in one, whatever the light does to it: 0 red, 1 green, 2 blue.
fn most(p: Px) -> Option<usize> {
    let k = (0..3).max_by_key(|i| p[*i]).unwrap();
    (p[3] == 255 && (0..3).all(|i| i == k || p[i] as u32 * 2 < p[k] as u32)).then_some(k)
}

/// The corners of a box, and its sides as four corners each, seen from outside.
const CORNERS: [[f32; 3]; 8] = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.], [0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]];
const SIDES: [[u32; 4]; 6] = [[3, 2, 1, 0], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];

fn cube(size: P3) -> Vec<P3> {
    CORNERS.map(|c| [c[0] * size[0], c[1] * size[1], c[2] * size[2]]).to_vec()
}

fn cut(s: [u32; 4]) -> [[u32; 3]; 2] {
    [[s[0], s[1], s[2]], [s[0], s[2], s[3]]]
}

fn stl(size: P3, more: impl Fn(usize) -> u16) -> Vec<u8> {
    let (p, t) = (cube(size), SIDES.map(cut).concat());
    let mut d = b"solid that isn't words".to_vec();
    d.resize(80, 0);
    d.extend((t.len() as u32).to_le_bytes());
    for (i, t) in t.iter().enumerate() {
        d.extend([0; 12]);
        t.iter().flat_map(|i| p[*i as usize]).for_each(|v| d.extend(v.to_le_bytes()));
        d.extend(more(i).to_le_bytes());
    }
    d
}

fn words_of_stl(size: P3) -> String {
    let p = cube(size);
    let facet = |t: [u32; 3]| format!(" facet normal 0 0 0\n  outer loop\n{}  endloop\n endfacet\n", t.map(|i| format!("   vertex {} {} {:e}\n", p[i as usize][0], p[i as usize][1], p[i as usize][2])).concat());
    format!("solid box\n{}endsolid box\n", SIDES.map(cut).concat().into_iter().map(facet).collect::<String>())
}

/// A ZIP with nothing packed.
fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let (mut d, mut list) = (vec![], vec![]);
    for (name, text) in files {
        let at = d.len() as u32;
        let both = |v: &mut Vec<u8>| {
            v.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            (0..2).for_each(|_| v.extend((text.len() as u32).to_le_bytes()));
            v.extend((name.len() as u16).to_le_bytes());
            v.extend([0, 0]);
        };
        d.extend(b"PK\x03\x04");
        both(&mut d);
        d.extend(name.as_bytes());
        d.extend(text.as_bytes());
        list.extend(b"PK\x01\x02\x14\x00");
        both(&mut list);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (at, n) = (d.len() as u32, files.len() as u16);
    d.extend(&list);
    d.extend(b"PK\x05\x06\0\0\0\0");
    d.extend([n.to_le_bytes(), n.to_le_bytes()].concat());
    d.extend((list.len() as u32).to_le_bytes());
    d.extend(at.to_le_bytes());
    d.extend([0, 0]);
    d
}

/// A box in 3MF's words. `more` is what stands at each triangle.
fn mesh(size: P3, more: impl Fn(usize) -> String) -> String {
    let p: String = cube(size).iter().map(|p| format!("<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", p[0], p[1], p[2])).collect();
    let t: String = SIDES.map(cut).concat().iter().enumerate().map(|(i, t)| format!("<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\" {}/>", t[0], t[1], t[2], more(i))).collect();
    format!("<mesh><vertices>{p}</vertices><triangles>{t}</triangles></mesh>")
}

fn threemf(resources: &str, build: &str, more: &[(&str, &str)]) -> Vec<u8> {
    let model = format!("<?xml version=\"1.0\"?><!-- > --><model unit=\"millimeter\" xmlns:p=\"x\"><resources>{resources}</resources><build>{build}</build></model>");
    let rels = "<Relationships><Relationship Target=\"/3D/3dmodel.model\" Id=\"a\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>";
    zip(&[&[("_rels/.rels", rels), ("3D/3dmodel.model", &model)], more].concat())
}

fn colors_of(s: &Solid) -> Vec<Option<Px>> {
    let mut c: Vec<_> = s.faces.iter().map(|f| s.looks[f.look as usize].color).collect();
    c.sort();
    c.dedup();
    c
}

fn has_size(s: &Solid, size: P3) {
    let is = s.part(None).size;
    assert!((0..3).all(|i| (is[i] - size[i]).abs() < 1e-4), "{is:?} {size:?}");
}

#[test]
fn stl_of_both_kinds() {
    let size = [4.0, 2.0, 1.0];
    for s in [made(&stl(size, |_| 0), Kind::Stl), made(words_of_stl(size).as_bytes(), Kind::Stl)] {
        let s = s.unwrap();
        assert_eq!((s.triangles(), s.points.len(), s.colored()), (12, 8, false), "points that coincide are one");
        has_size(&s, size);
    }
    // Red, green and blue with five bits each; and what Magics writes.
    let s = made(&stl(size, |i| 0x8000 | if i < 6 { 31 << 10 } else { 31 }), Kind::Stl).unwrap();
    assert!(s.colored() && s.tints[0][0] == RED && s.tints[11][0] == BLUE);
    let mut d = stl(size, |i| if i < 6 { 31 } else { 0x8000 });
    d[..10].copy_from_slice(b"COLOR=\x00\x00\xff\xff");
    let s = made(&d, Kind::Stl).unwrap();
    assert!(s.tints[0][0] == RED && s.tints[11][0] == BLUE);
}

#[test]
fn obj_with_what_lies_beside_it() {
    let dir = std::env::temp_dir().join(format!("thrivepaint-obj-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Textures")).unwrap();
    // Two by two: what is at the top of the picture is at the top of the side it is on.
    let px = [RED, RED, BLUE, BLUE];
    let doc = crate::document::Document::of(2, 2, vec![crate::document::Layer::new("", crate::raster::Raster::from_pixels(2, 2, &px))]);
    files::save(&doc, &dir.join("Textures/two.png"), files::Kind::Png, &files::Options::of(files::Kind::Png)).unwrap();
    std::fs::write(dir.join("Box.MTL"), "newmtl the one\nKd 0 1 0\nnewmtl pic\nKd 0 0 0\nmap_Kd -s 1 1 1 -clamp on C:\\somewhere\\Textures\\TWO.PNG\n").unwrap();
    let points: String = cube([2.0, 2.0, 2.0]).iter().map(|p| format!("v {} {} {}\n", p[0], p[1], p[2])).collect();
    // The front as the picture, the rest green; the last side counted from the end.
    let obj = format!("mtllib box.mtl\n{points}vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl pic\nf 1/1 2/2 6/3 \\\n5/4\nusemtl the one\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\nf 4 3 2 1\nf -4 -3 -2 -1\n");
    std::fs::write(dir.join("box.obj"), obj).unwrap();
    let mut s = open(&dir.join("box.obj"), &Stop::default()).unwrap();
    assert_eq!((s.triangles(), s.up, s.missing.len()), (12, Up::Y, 0));
    s.up = Up::Z;
    let px = seen(&s, eye(0.0, 0.0), PLAIN, (64, 64));
    assert_eq!((most(px[64 * 12 + 32]), most(px[64 * 52 + 32])), (Some(0), Some(2)));
    assert_eq!(most(seen(&s, eye(180.0, 0.0), PLAIN, (64, 64))[64 * 32 + 32]), Some(1));
    std::fs::remove_dir_all(&dir).unwrap();
    let gone = made(b"mtllib a.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3", Kind::Obj).unwrap();
    assert_eq!(gone.missing, ["a.mtl"]);
    assert!(made(b"L\x01\x02\0\0\0", Kind::Obj).is_err_and(|e| e.contains("program")));
}

#[test]
fn a_face_that_bulges_inwards() {
    // An L: cut as a fan from its first corner it would cover what isn't there.
    let s = made(b"v 0 2 0\nv 0 0 0\nv 2 0 0\nv 2 1 0\nv 1 1 0\nv 1 2 0\nf 1 2 3 4 5 6", Kind::Obj).unwrap();
    let area: f32 = s.faces.iter().map(|f| {
        let [a, b, c] = f.p.map(|i| s.points[i as usize]);
        let n = solid::cross(solid::sub(b, a), solid::sub(c, a));
        solid::dot(n, n).sqrt() / 2.0
    }).sum();
    assert_eq!((s.triangles(), area), (4, 3.0));
}

#[test]
fn off_and_ply() {
    let size = [3.0, 2.0, 1.0];
    let points = |more: &str| cube(size).iter().map(|p| format!("{} {} {}{more}\n", p[0], p[1], p[2])).collect::<String>();
    let faces = |more: &str| SIDES.iter().map(|s| format!("4 {} {} {} {}{more}\n", s[0], s[1], s[2], s[3])).collect::<String>();
    for t in [format!("OFF\n# a box\n8 6 0\n{}{}", points(""), faces(" 255 0 0")), format!("COFF 8 6 0\n{}{}", points(" 1.0 0.0 0.0 1.0"), faces(""))] {
        let s = made(t.as_bytes(), Kind::Off).unwrap();
        has_size(&s, size);
        assert!(s.triangles() == 12 && s.tints.iter().all(|t| *t == [RED; 3]));
    }
    let head = |form: &str| format!("ply\nformat {form} 1.0\ncomment a box\nelement vertex 8\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face 6\nproperty list uchar int vertex_indices\nend_header\n");
    let mut all = vec![format!("{}{}{}", head("ascii"), points(" 255 0 0"), faces("")).into_bytes()];
    for (form, big) in [("binary_little_endian", false), ("binary_big_endian", true)] {
        let mut d = head(form).into_bytes();
        let four = |b: [u8; 4]| if big { [b[3], b[2], b[1], b[0]] } else { b };
        for p in cube(size) {
            p.iter().for_each(|v| d.extend(four(v.to_le_bytes())));
            d.extend([255, 0, 0]);
        }
        for s in SIDES {
            d.push(4);
            s.iter().for_each(|v| d.extend(four(v.to_le_bytes())));
        }
        all.push(d);
    }
    for d in all {
        let s = made(&d, Kind::Ply).unwrap();
        has_size(&s, size);
        assert!(s.triangles() == 12 && s.tints.iter().all(|t| *t == [RED; 3]));
    }
    assert!(made(b"ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nend_header\n1\n", Kind::Ply).is_err_and(|e| e.contains("only points")));
}

#[test]
fn amf_with_materials_and_places() {
    let p: String = cube([1.0; 3]).iter().map(|p| format!("<vertex><coordinates><x>{}</x><y>{}</y><z>{}</z></coordinates></vertex>", p[0], p[1], p[2])).collect();
    let t: String = SIDES.map(cut).concat().iter().map(|t| format!("<triangle><v1>{}</v1><v2>{}</v2><v3>{}</v3></triangle>", t[0], t[1], t[2])).collect();
    let d = format!("<?xml version=\"1.0\"?><amf unit=\"inch\"><material id=\"2\"><color><r>1</r><g>0</g><b>0</b></color></material><object id=\"0\"><mesh><vertices>{p}</vertices><volume materialid=\"2\">{t}</volume></mesh></object><constellation id=\"1\"><instance objectid=\"0\"><deltax>0</deltax></instance><instance objectid=\"0\"><deltax>3</deltax><rz>90</rz></instance></constellation></amf>");
    for d in [d.clone().into_bytes(), zip(&[("box.amf", &d)])] {
        let s = made(&d, Kind::Amf).unwrap();
        assert_eq!((s.triangles(), s.unit, colors_of(&s)), (24, "in", vec![Some(RED)]));
        // The second is turned to the left round the corner that is moved to 3.
        has_size(&s, [3.0, 1.0, 1.0]);
    }
}

#[test]
fn threemf_by_its_own_rules() {
    let colors = "<m:colorgroup id=\"5\"><m:color color=\"#FF0000FF\"/><m:color color=\"#0000FF\"/></m:colorgroup><basematerials id=\"6\"><base name=\"a\" displaycolor=\"#FF0000\"/></basematerials>";
    let one = format!("<object id=\"1\" pid=\"6\" pindex=\"0\">{}</object>", mesh([1.0; 3], |i| if i < 4 { "pid=\"5\" p1=\"1\"".into() } else { String::new() }));
    // Two of them in another object, the second twice as large and moved; and one that is only support.
    let two = format!("<object id=\"2\"><components><component objectid=\"1\"/><component objectid=\"1\" transform=\"2 0 0 0 2 0 0 0 2 10 0 0\"/></components></object><object id=\"3\" type=\"support\">{}</object>", mesh([100.0; 3], |_| String::new()));
    let s = made(&threemf(&format!("{colors}{one}{two}"), "<item objectid=\"2\"/><item objectid=\"3\"/>", &[]), Kind::ThreeMf).unwrap();
    assert_eq!((s.triangles(), s.unit, colors_of(&s)), (24, "mm", vec![Some(BLUE), Some(RED)]));
    has_size(&s, [12.0, 2.0, 2.0]);
    // Made of itself.
    let s = threemf("<object id=\"1\"><components><component objectid=\"1\"/><component objectid=\"1\"/><component objectid=\"1\"/></components></object>", "<item objectid=\"1\"/>", &[]);
    assert!(made(&s, Kind::ThreeMf).is_err());
}

#[test]
fn threemf_the_way_slicers_write_it() {
    // The model in a file of its own, filaments and plates in others. Part 11 has the second filament, 12 is a hole.
    let parts = format!("<?xml version=\"1.0\"?><model><resources><object id=\"11\">{}</object><object id=\"12\">{}</object></resources></model>", mesh([2.0; 3], |i| if i == 2 { "paint_color=\"4\"".into() } else { String::new() }), mesh([9.0; 3], |_| String::new()));
    let main = "<object id=\"1\"><components><component p:path=\"/3D/Objects/a.model\" objectid=\"11\"/><component p:path=\"/3D/Objects/a.model\" objectid=\"12\"/></components></object>";
    let notes = "<config><object id=\"1\"><metadata key=\"extruder\" value=\"1\"/><part id=\"11\" subtype=\"normal_part\"><metadata key=\"extruder\" value=\"2\"/></part><part id=\"12\" subtype=\"negative_part\"/></object><plate><metadata key=\"plater_id\" value=\"1\"/><metadata key=\"plater_name\" value=\"\"/><model_instance><metadata key=\"object_id\" value=\"1\"/><metadata key=\"instance_id\" value=\"0\"/></model_instance></plate><plate><metadata key=\"plater_name\" value=\"the &amp; other\"/><model_instance><metadata key=\"object_id\" value=\"1\"/><metadata key=\"instance_id\" value=\"1\"/></model_instance></plate></config>";
    let project = "{\n \"filament_colour\": [\n  \"#FF0000\",\n  \"#0000FF\"\n ],\n \"x\": [\"#00FF00\"]\n}";
    let d = threemf(main, "<item objectid=\"1\"/><item objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 300 0 0\"/>", &[("3D/Objects/a.model", &parts), ("Metadata/model_settings.config", notes), ("Metadata/project_settings.config", project)]);
    let s = made(&d, Kind::ThreeMf).unwrap();
    assert_eq!((s.triangles(), colors_of(&s)), (24, vec![Some(BLUE), Some(RED)]));
    assert_eq!(s.groups.iter().map(|g| (g.name.as_str(), g.faces.clone())).collect::<Vec<_>>(), [("Plate 1", 0..12), ("Plate 2: the & other", 12..24)]);
    assert_eq!(s.part(Some(1)).size, [2.0; 3]);
    // PrusaSlicer's way: runs of triangles, and the colors in a file like an .ini.
    let notes = "<config><object id=\"1\"><volume firstid=\"0\" lastid=\"5\"><metadata type=\"volume\" key=\"extruder\" value=\"2\"/></volume><volume firstid=\"6\" lastid=\"11\"><metadata type=\"volume\" key=\"volume_type\" value=\"ParameterModifier\"/></volume></object></config>";
    let d = threemf(&format!("<object id=\"1\">{}</object>", mesh([2.0; 3], |_| String::new())), "<item objectid=\"1\"/>", &[("Metadata/Slic3r_PE_model.config", notes), ("Metadata/Slic3r_PE.config", "; a = 1\n; extruder_colour = \"\";\"\"\n; filament_colour = #FF0000;#0000FF\n")]);
    let s = made(&d, Kind::ThreeMf).unwrap();
    assert_eq!((s.triangles(), colors_of(&s)), (6, vec![Some(BLUE)]));
}

#[test]
fn painted_faces_are_cut_up_without_a_rest() {
    let area = |s: &Solid, c: Option<Px>| s.faces.iter().filter(|f| s.looks[f.look as usize].color == c).map(|f| {
        let [a, b, c] = f.p.map(|i| s.points[i as usize]);
        let n = solid::cross(solid::sub(b, a), solid::sub(c, a));
        solid::dot(n, n).sqrt() / 2.0
    }).sum::<f32>();
    // Cut on three sides: one piece in the second filament, the others as the whole. Then on one side, and on two.
    for (paint, blue) in [("80003", 0.25), ("0803", 0.0), ("0008", 1.0), ("801", 0.5), ("8001", 0.5)] {
        let d = threemf(&format!("<object id=\"1\">{}</object>", mesh([1.0; 3], |i| if i == 0 { format!("paint_color=\"{paint}\"") } else { String::new() })), "<item objectid=\"1\"/>", &[("Metadata/project_settings.config", "\"filament_colour\": [\"#FF0000\", \"#0000FF\"]")]);
        let s = made(&d, Kind::ThreeMf).unwrap();
        let (b, r) = (area(&s, Some(BLUE)), area(&s, Some(RED)));
        assert!((b + r - 6.0).abs() < 1e-5, "{paint}: {b} {r}");
        if blue > 0.0 {
            assert!((b - blue / 2.0).abs() < 0.26, "{paint}: {b}");
        }
    }
}

#[test]
fn from_the_programs_beside_it() {
    let mut d = b"TPM1".to_vec();
    let put = |d: &mut Vec<u8>, v: &[u32]| v.iter().for_each(|v| d.extend(v.to_le_bytes()));
    put(&mut d, &[1, 0, 0, 0, 7]);
    d.extend(b"x/a.png");
    put(&mut d, &[2, 1]);
    d.extend(RED);
    put(&mut d, &[0, 0]);
    d.extend([0; 4]);
    put(&mut d, &[u32::MAX, 1, 0, 1, 3, 2]);
    [0f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 1., 0., 0., 1.].iter().for_each(|v| d.extend(v.to_le_bytes()));
    // The second names a point that isn't there.
    put(&mut d, &[0, 1, 2, 0, 1, 3]);
    let m = beside::model(&d, None, Kind::Gltf).unwrap();
    assert_eq!((m.faces.len(), m.up, &m.missing[..]), (1, Up::Y, &["x/a.png".to_string()][..]));
    assert_eq!(Solid::of(m).unwrap().corners[0][0], [0, 0, 32767]);
    for n in 0..d.len() {
        assert!(beside::model(&d[..n], None, Kind::Step).is_none(), "{n}");
    }
}

#[test]
fn every_view_shows_its_own_side() {
    // Each side of the box in a color of its own.
    let (p, sides): (String, String) = (cube([2.0; 3]).iter().map(|p| format!("{} {} {}\n", p[0], p[1], p[2])).collect(), SIDES.iter().zip(["255 255 0", "255 0 255", "255 0 0", "0 255 0", "0 0 255", "0 255 255"]).map(|(s, c)| format!("4 {} {} {} {} {c}\n", s[0], s[1], s[2], s[3])).collect());
    let mut s = made(format!("OFF\n8 6 0\n{p}{sides}").as_bytes(), Kind::Off).unwrap();
    let at = |s: &Solid, name: &str| {
        let v = VIEWS.iter().find(|v| v.0 == name).unwrap();
        let p = seen(s, eye(v.1, v.2), PLAIN, (40, 40))[40 * 20 + 20];
        [p[0] > 90, p[1] > 90, p[2] > 90]
    };
    for (name, color) in [("Bottom", [true, true, false]), ("Top", [true, false, true]), ("Front", [true, false, false]), ("Right", [false, true, false]), ("Back", [false, false, true]), ("Left", [false, true, true])] {
        assert_eq!(at(&s, name), color, "{name}");
    }
    // With y up, what was behind is above.
    s.up = Up::Y;
    assert_eq!((at(&s, "Top"), at(&s, "Front")), ([false, false, true], [true, false, true]));
}

#[test]
fn it_fits_and_keeps_its_shape() {
    let s = made(&stl([4.0, 1.0, 2.0], |_| 0), Kind::Stl).unwrap();
    let around = |px: &[Px], w: usize| {
        let on: Vec<(usize, usize)> = px.iter().enumerate().filter(|p| p.1[3] > 127).map(|(i, _)| (i % w, i / w)).collect();
        let of = |f: fn(&(usize, usize)) -> usize| (on.iter().map(f).min().unwrap(), on.iter().map(f).max().unwrap());
        (of(|p| p.0), of(|p| p.1))
    };
    let ((x0, x1), (y0, y1)) = around(&seen(&s, eye(0.0, 0.0), PLAIN, (200, 160)), 200);
    assert_eq!((x0, 199 - x1, y1 - y0 + 1), (8, 8, 92), "184 of 200 wide, and half as high");
    assert!(y0.abs_diff(159 - y1) <= 1);
    for perspective in [false, true] {
        for (_, turn, tilt) in VIEWS {
            let ((x0, x1), (y0, y1)) = around(&seen(&s, Eye { perspective, roll: 20.0, ..eye(turn, tilt) }, PLAIN, (120, 200)), 120);
            assert!(x0 > 1 && x1 < 118 && y0 > 1 && y1 < 198 && (x1 - x0 > 106 || y1 - y0 > 180), "{turn} {tilt}: {x0} {x1} {y0} {y1}");
        }
    }
}

#[test]
fn round_stays_round_and_edges_stay_edges() {
    // A column with 24 sides: 15 degrees from one to the next, and a lid.
    let n = 24;
    let ring = |z: f32| (0..n).map(move |i| { let a = (i as f32 * 360.0 / n as f32).to_radians(); format!("v {} {} {z}\n", a.cos(), a.sin()) }).collect::<String>();
    let sides: String = (0..n).map(|i| { let j = (i + 1) % n; format!("f {} {} {} {}\n", i + 1, j + 1, j + n + 1, i + n + 1) }).collect();
    let lid: String = (0..n).map(|i| format!(" {}", i + n + 1)).collect();
    let mut s = made(format!("{}{}{sides}f{lid}\n", ring(0.0), ring(2.0)).as_bytes(), Kind::Obj).unwrap();
    s.up = Up::Z;
    let row = |smooth: bool| seen(&s, eye(7.5, 0.0), Style { smooth, ..PLAIN }, (200, 200))[200 * 100..200 * 101].to_vec();
    let jumps = |r: &[Px]| r.windows(2).filter(|w| w[0][3] == 255 && w[1][3] == 255 && w[0][0].abs_diff(w[1][0]) > 5).count();
    let (round, flat) = (jumps(&row(true)), jumps(&row(false)));
    assert!(round < 4 && flat >= 7, "{round} {flat}");
    // The lid doesn't bend over the edge.
    let top = s.faces.len() - 1;
    assert!(s.corners[top].iter().all(|c| *c == [0, 0, 32767] || *c == [0, 0, -32767]), "{:?}", s.corners[top]);
}

#[test]
fn outlines_go_round_it_and_along_its_edges() {
    let s = made(&stl([2.0; 3], |_| 0), Kind::Stl).unwrap();
    let dark = |outline: f32| {
        let px = seen(&s, eye(-45.0, 35.0), Style { outline, ..PLAIN }, (200, 200));
        // Along the middle of the picture from the left: round, over the edge in the middle, round.
        let row = &px[200 * 130..200 * 131];
        let mut runs = 0;
        for w in row.windows(2) {
            runs += ((w[0][0] >= 60 || w[0][3] < 200) && w[1][0] < 60 && w[1][3] >= 200) as usize;
        }
        runs
    };
    assert_eq!((dark(0.0), dark(3.0)), (0, 3));
}

#[test]
fn parts_that_do_not_quite_meet() {
    // Two plates with a crack between them that only one place in a pixel falls into.
    let s = made(b"v 0 0 0\nv 1 0 0\nv 1 0 1\nv 0 0 1\nv 1.0005 0 0\nv 2 0 0\nv 2 0 1\nv 1.0005 0 1\nv 0 5 0\nv 2 5 0\nv 2 5 1\nv 0 5 1\nf 1 2 3 4\nf 5 6 7 8\nf 9 10 11 12", Kind::Obj).unwrap();
    let mut s = s;
    s.up = Up::Z;
    let px = seen(&s, eye(0.0, 0.0), Style { outline: 3.0, ..PLAIN }, (301, 200));
    let inner: Vec<Px> = (80..120).flat_map(|y| (30..270).map(move |x| (x, y))).map(|(x, y)| px[y * 301 + x]).collect();
    assert!(inner.iter().all(|p| *p == inner[0]), "a line where there is none");
}

#[test]
fn large_pictures_come_out_as_small_ones_do() {
    // So wide that fewer rows are worked on at a time.
    let s = made(&stl([40.0, 1.0, 1.0], |_| 0), Kind::Stl).unwrap();
    let p = s.part(None);
    let mut e = eye(20.0, 30.0);
    e.fit(&s, &p, (9000.0, 300.0));
    let style = Style { outline: 4.0, ..PLAIN };
    let big = draw(&s, &p, &e, &style, (9000, 300), 4, &Stop::default()).unwrap();
    let mut seams = 0;
    for y in 1..300 {
        let row = |y: usize| &big[y * 9000..(y + 1) * 9000];
        seams += row(y).iter().zip(row(y - 1)).filter(|(a, b)| a[3] != b[3]).count() / 4000;
    }
    assert_eq!(seams, 0, "no row differs from the next all along");
    let stop = Stop::default();
    stop.stop();
    assert!(draw(&s, &p, &e, &style, (900, 300), 4, &stop).is_none());
}

#[test]
fn damaged_ones_are_refused_or_read_as_far_as_they_go() {
    let size = [2.0; 3];
    let obj = format!("{}f 1 2 3 4\nf 5//1 6 7 8\n", cube(size).iter().map(|p| format!("v {} {} {} 1 0 0\n", p[0], p[1], p[2])).collect::<String>());
    let off = format!("OFF\n8 6 0\n{}{}", cube(size).iter().map(|p| format!("{} {} {}\n", p[0], p[1], p[2])).collect::<String>(), SIDES.iter().map(|s| format!("4 {} {} {} {}\n", s[0], s[1], s[2], s[3])).collect::<String>());
    let ply = format!("ply\nformat binary_little_endian 1.0\nelement vertex 8\nproperty float x\nproperty float y\nproperty float z\nelement face 6\nproperty list uchar int vertex_indices\nend_header\n{}", "\0\u{1}\u{2}\u{3}".repeat(60));
    let mf = threemf(&format!("<object id=\"1\">{}</object>", mesh(size, |i| if i == 3 { "paint_color=\"83C0\"".into() } else { String::new() })), "<item objectid=\"1\"/>", &[]);
    let amf = b"<amf><object id=\"0\"><mesh><vertices><vertex><coordinates><x>1</x><y>2</y><z>3</z></coordinates></vertex></vertices><volume><triangle><v1>0</v1><v2>0</v2><v3>0</v3></triangle></volume></mesh></object></amf>".to_vec();
    let all = [(stl(size, |_| 0), Kind::Stl), (words_of_stl(size).into_bytes(), Kind::Stl), (obj.into_bytes(), Kind::Obj), (off.into_bytes(), Kind::Off), (ply.into_bytes(), Kind::Ply), (mf, Kind::ThreeMf), (amf, Kind::Amf)];
    let mut n = 0x2545_F491u64;
    let mut dice = |m: usize| {
        n ^= n << 13;
        n ^= n >> 7;
        n ^= n << 17;
        (n >> 8) as usize % m
    };
    let tries = std::env::var("ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
    let mut whole = 0;
    for (d, kind) in &all {
        for _ in 0..tries {
            let mut d = d.clone();
            for _ in 0..1 + dice(4) {
                let at = dice(d.len());
                match dice(5) {
                    0 => d[at] = dice(256) as u8,
                    1 => d.truncate(at + 1),
                    2 => d[at] ^= 1 << dice(8),
                    3 => d.splice(at..at, [b"999999999", b"-1 nan 1e", b"</mesh><m"][dice(3)].iter().copied()).for_each(drop),
                    _ => {
                        let to = (at + dice(30)).min(d.len());
                        d.drain(at..to).for_each(drop);
                        d.push(0);
                    }
                }
            }
            if let Ok(s) = made(&d, *kind) {
                whole += 1;
                let style = Style { outline: 2.0, ..PLAIN };
                assert_eq!(seen(&s, eye(30.0, 20.0), style, (24, 20)).len(), 480);
                seen(&s, Eye { perspective: true, ..eye(0.0, 90.0) }, style, (7, 9));
            }
        }
    }
    assert!(whole > 100);
}

// ---- on a layer ----

use crate::{adjust::Adjust, brush::Tip, document::{Document, Layer}, editor::{Button, Editor, Options, Tool}, geom::{pt, Mods, Pt, Rect}, open::Hold, ops::Turn, raster::Raster, transform::Sampling};

const NONE: Mods = Mods { shift: false, ctrl: false, alt: false };
const WHITE: Px = [255; 4];

/// Blue on top, red on the side that faces the front, the rest green.
fn block() -> Arc<Solid> {
    let of = |i: usize| ["0 0.8 0", "0 0 0.8", "0.8 0 0", "0 0.8 0", "0 0.8 0", "0 0.8 0"][i];
    let p = cube([40.0, 20.0, 10.0]);
    let points: String = (0..6).flat_map(|i| SIDES[i].map(|k| format!("v {} {} {} {}\n", p[k as usize][0], p[k as usize][1], p[k as usize][2], of(i)))).collect();
    let faces: String = (0..6).map(|i| format!("f {} {} {} {}\n", i * 4 + 1, i * 4 + 2, i * 4 + 3, i * 4 + 4)).collect();
    let mut s = made((points + &faces).as_bytes(), Kind::Obj).unwrap();
    s.up = Up::Z;
    Arc::new(s)
}

fn flat() -> Looks {
    Looks { perspective: false, ..Looks::default() }
}

/// A picture with the block on its own layer, seen from the front.
fn stage() -> Editor {
    let mut e = Editor::new(Document::new(300, 200, WHITE), "New Image");
    e.add_model("block".into(), Figure::new(block(), (300, 200), flat()));
    e.pose("Look From the Front", false, |f| f.show_so((300, 200), |f| f.look_from(0.0, 0.0, 0.0)));
    e.sharpen();
    e
}

fn pull(e: &mut Editor, o: &Options, b: Button, m: Mods, from: Pt, to: Pt) {
    e.press(Tool::Model, o, from, b, m, 3.0);
    e.drag(o, from.mid(to), m, false);
    e.drag(o, to, m, false);
    e.release(o);
}

fn options(e: &Editor) -> Options {
    Options { model: e.figure().unwrap().pose.looks, ..Options::default() }
}

/// Where there is anything of it.
fn extent(px: &Raster) -> Rect {
    let mut r = Rect::EMPTY;
    for (i, p) in px.to_pixels().iter().enumerate() {
        if p[3] > 0 {
            let (x, y) = (i as i32 % px.w as i32, i as i32 / px.w as i32);
            r = r.or(Rect::new(x, y, x + 1, y + 1));
        }
    }
    r
}

/// The same as if its layer were drawn now, from nothing.
fn drawn_afresh(l: &Layer) -> bool {
    let f = l.figure().expect("it still is a model");
    let mut g = Figure::new(f.solid.clone(), (l.px.w, l.px.h), f.pose.looks);
    g.choose(f.pose.group);
    g.pose = f.pose;
    g.show(g.draw((l.px.w, l.px.h), Detail::Fine, &Stop::default()).unwrap());
    let (a, b) = (g.px().to_pixels(), l.px.to_pixels());
    // Along its edges a pixel may weigh a place or two out of sixteen differently.
    let wrong: Vec<_> = (0..a.len()).filter(|i| a[*i][3].abs_diff(b[*i][3]) > 40 || a[*i][3] == 255 && b[*i][3] == 255 && (0..3).any(|k| a[*i][k].abs_diff(b[*i][k]) > 40)).collect();
    if wrong.len() > 4 {
        let i = wrong[0];
        println!("{} wrong, the first at {}, {}: {:?}, not {:?}", wrong.len(), i as u32 % l.px.w, i as u32 / l.px.w, b[i], a[i]);
    }
    wrong.len() <= 4
}

#[test]
fn a_model_stands_on_its_own_layer() {
    let mut e = stage();
    assert_eq!((e.doc.layers.len(), e.doc.active, e.history.now().name), (2, 1, "Look From the Front"));
    assert!(e.undrawn().is_none() && drawn_afresh(e.doc.layer()));
    // 40 by 10 of it in 300 by 200, with a little room left.
    assert_eq!(extent(&e.doc.layer().px), Rect::new(12, 65, 288, 135));
    assert_eq!(most(e.doc.layer().px.get(150, 100)), Some(0));
    // Seen from above, the blue side shows.
    e.pose("Look From Above", false, |f| f.look_from(0.0, 90.0, 0.0));
    let (i, f) = e.undrawn().map(|(i, f)| (i, f.clone())).unwrap();
    assert_eq!((i, f.corners().is_none()), (1, true));
    e.show_drawn(i, f.draw((300, 200), Detail::Rough(1.0), &Stop::default()).unwrap());
    assert!(e.undrawn().is_some() && e.figure().unwrap().corners().is_some());
    assert_eq!(most(e.doc.layer().px.get(150, 100)), Some(2));
    // Drawn better is the same step, and the same file if it was saved.
    let steps = e.history.steps().len();
    e.mark_saved();
    e.take_dirty();
    let (i, f) = e.undrawn().map(|(i, f)| (i, f.clone())).unwrap();
    e.show_drawn(i, f.draw((300, 200), Detail::Fine, &Stop::default()).unwrap());
    assert!(e.undrawn().is_none() && e.is_saved() && e.history.steps().len() == steps && !e.take_dirty().is_empty());
    e.undo(Tool::Model);
    assert!(e.undrawn().is_none() && e.figure().is_some());
    assert_eq!(most(e.doc.layer().px.get(150, 100)), Some(0));
    e.redo(Tool::Model);
    assert!(e.undrawn().is_none());
    assert_eq!(most(e.doc.layer().px.get(150, 100)), Some(2));
    e.go_to(0, Tool::Model);
    assert!(e.figure().is_none() && e.doc.layers.len() == 1);
}

#[test]
fn a_hand_turns_moves_and_resizes_it() {
    let mut e = stage();
    let o = options(&e);
    let start = e.figure().unwrap().pose;
    // Down, and its top comes round to the front.
    pull(&mut e, &o, Button::Left, NONE, pt(150.0, 100.0), pt(150.0, 100.0 + start.size * 80f64.to_radians()));
    let now = e.figure().unwrap().pose;
    assert!((now.tilt - 80.0).abs() < 0.1 && now.turn.abs() < 1e-3 && now.at == start.at, "{now:?}");
    assert_eq!(e.history.now().name, "Turn 3D Model");
    e.sharpen();
    assert_eq!(most(e.doc.layer().px.get(150, 100)), Some(2));
    e.undo(Tool::Model);
    // In even steps, across and rolled.
    let shift = Mods { shift: true, ..NONE };
    pull(&mut e, &o, Button::Left, shift, pt(150.0, 100.0), pt(150.0 + start.size * 0.5, 101.0));
    assert_eq!((e.figure().unwrap().pose.turn, e.figure().unwrap().pose.tilt), (30.0, 0.0));
    e.undo(Tool::Model);
    pull(&mut e, &o, Button::Right, shift, pt(250.0, 100.0), pt(150.0, 0.0));
    assert_eq!((e.figure().unwrap().pose.roll, e.history.now().name), (90.0, "Roll 3D Model"));
    e.sharpen();
    let up = extent(&e.doc.layer().px);
    assert!(up.w() == 69 || up.w() == 70, "{up:?}");
    e.undo(Tool::Model);
    // Moved by whole pixels nothing has to be drawn again as long as all of it can be seen.
    let ctrl = Mods { ctrl: true, ..NONE };
    pull(&mut e, &o, Button::Left, ctrl, pt(150.0, 100.0), pt(157.0, 120.0));
    assert!(e.undrawn().is_none());
    assert_eq!(extent(&e.doc.layer().px), Rect::new(19, 85, 295, 155));
    assert!(drawn_afresh(e.doc.layer()));
    let c = e.figure().unwrap().corners().unwrap();
    let handle = c[2] + pt(7.8, 7.8);
    // Put somewhere by hand it stays there, whichever side of it is asked for.
    let size = e.figure().unwrap().pose.size;
    e.pose("Turn 3D Model", false, |f| f.show_so((300, 200), |f| f.look_from(90.0, 0.0, 0.0)));
    assert_eq!(e.figure().unwrap().pose.size, size);
    e.undo(Tool::Model);
    pull(&mut e, &o, Button::Left, NONE, handle, handle + pt(-60.0, 0.0));
    assert_eq!(e.history.now().name, "Move 3D Model");
    assert_eq!(extent(&e.doc.layer().px), Rect::new(0, 85, 235, 155));
    // What was outside comes back.
    assert!(e.undrawn().is_none());
    pull(&mut e, &o, Button::Left, ctrl, pt(100.0, 100.0), pt(153.0, 80.0));
    assert!(e.undrawn().is_some());
    e.sharpen();
    assert_eq!(extent(&e.doc.layer().px), Rect::new(12, 65, 288, 135));
    // A corner: the one across stays.
    let c = e.figure().unwrap().corners().unwrap();
    pull(&mut e, &o, Button::Left, NONE, c[2], c[0].mid(c[2]));
    let d = e.figure().unwrap().corners().unwrap();
    assert!(d[0].dist(c[0]) < 1e-6 && d[2].dist(c[0].mid(c[2])) < 1e-6, "{c:?} {d:?}");
    assert_eq!(e.history.now().name, "Resize 3D Model");
    pull(&mut e, &o, Button::Left, Mods { alt: true, ..NONE }, d[1], pt(d[1].x + 69.0, d[1].y - 17.25));
    let f = e.figure().unwrap().corners().unwrap();
    assert!(f[0].mid(f[2]).dist(d[0].mid(d[2])) < 1e-6 && (f[1].x - d[1].x - 69.0).abs() < 1e-6, "{d:?} {f:?}");
    e.sharpen();
    assert!(drawn_afresh(e.doc.layer()));
    // Given up in the middle it stands as before.
    let was = e.figure().unwrap().pose;
    let steps = e.history.steps().len();
    e.press(Tool::Model, &o, pt(100.0, 100.0), Button::Left, NONE, 3.0);
    e.drag(&o, pt(180.0, 100.0), NONE, false);
    assert!(e.beginning() && e.figure().unwrap().pose != was);
    e.cancel(Tool::Model);
    assert_eq!((e.figure().unwrap().pose, e.history.steps().len()), (was, steps));
    e.sharpen();
    assert!(drawn_afresh(e.doc.layer()));
}

/// A picture of nothing but the block, as a model is opened from its file.
fn alone() -> Editor {
    let mut doc = Document::of(300, 200, vec![Layer::of_model("block", Figure::new(block(), (300, 200), Looks::default()))]);
    assert!(crate::ops::make_room(&mut doc, true));
    doc.at = (0, 0);
    let mut e = Editor::new(doc, "Open");
    e.sharpen();
    e
}

/// Whether all of it is drawn inside the picture, with nothing at its edge.
fn whole(e: &mut Editor) -> bool {
    e.sharpen();
    let x = extent(&e.doc.layer().px);
    !x.is_empty() && x.x0 > 0 && x.y0 > 0 && x.x1 < e.doc.w as i32 && x.y1 < e.doc.h as i32
}

#[test]
fn a_model_alone_is_never_cut_off() {
    let mut e = alone();
    let (w, h) = (e.doc.w, e.doc.h);
    let size = e.doc.layer().figure().unwrap().pose.size;
    assert!(e.doc.only_models() && w == h && whole(&mut e), "{w} {h}");
    // Turned any way, it stays inside, keeps its size, and the picture stays as it is.
    assert!(e.pick_up());
    for (turn, tilt, roll) in [(0., 0., 0.), (90., 0., 0.), (0., 90., 0.), (37., 61., 23.), (-45., 35.26, 0.), (180., -90., 90.), (12., 3., 171.)] {
        e.pose("Turn 3D Model", false, |f| f.show_so((w, h), |f| f.look_from(turn, tilt, roll)));
        let f = e.figure().unwrap().pose;
        assert!((e.doc.w, e.doc.h, e.doc.at, f.size) == (w, h, (0, 0), size) && whole(&mut e), "{turn} {tilt} {roll}");
    }
    // Moved past the top left: the picture grows there when the hand lets go, the model whole in it, and
    // stays where the hand put it.
    let o = options(&e);
    let (c, was) = (e.figure().unwrap().corners().unwrap(), e.figure().unwrap().pose.at);
    let handle = c[2] + pt(3.0 * 2.6, 3.0 * 2.6);
    // It grows while the hand still holds it, and the hand goes on from where it is.
    e.press(Tool::Model, &o, handle, Button::Left, NONE, 3.0);
    e.drag(&o, handle - pt(100.0, 75.0), NONE, false);
    let half = e.doc.at;
    assert!(half.0 < 0 && half.1 < 0 && e.undrawn().is_some(), "{half:?}");
    let to = handle - pt(200.0, 150.0) - pt(half.0 as f64, half.1 as f64);
    e.drag(&o, to, NONE, false);
    e.release(&o);
    let (at, now) = (e.doc.at, e.figure().unwrap().pose.at);
    assert_eq!(e.history.now().name, "Move 3D Model");
    assert!(at.0 < 0 && at.1 < 0 && e.doc.w >= w + (-at.0) as u32 && e.doc.h >= h + (-at.1) as u32, "{at:?} {} {}", e.doc.w, e.doc.h);
    assert!((now + pt(at.0 as f64, at.1 as f64)).dist(was - pt(200.0, 150.0)) < 1e-6 && whole(&mut e), "{was:?} {now:?} {at:?}");
    // As large as fits however it is turned: just inside the picture.
    let (pw, ph) = (e.doc.w, e.doc.h);
    e.pose("Resize 3D Model", false, |f| f.fit_room((pw, ph)));
    let r = e.figure().unwrap().room();
    assert!(r.and(e.doc.bounds()) == r && r.w() >= pw.min(ph) as i32 - 2 && (e.doc.w, e.doc.h) == (pw, ph), "{r:?}");
    e.pose("Turn 3D Model", false, |f| f.show_so((pw, ph), |f| f.look_from(33.0, 44.0, 55.0)));
    assert!((e.doc.w, e.doc.h) == (pw, ph) && whole(&mut e));
    // Undone, the picture is as it was.
    for _ in 0..3 {
        e.undo(Tool::Model);
    }
    assert_eq!((e.doc.w, e.doc.h, e.doc.at), (w, h, (0, 0)));
    // Canvas Size is the picture's own: it may cut the model, until the model is turned again.
    e.canvas_size(100, 100, 96.0, (1, 1), WHITE);
    assert!((e.doc.w, e.doc.h) == (100, 100) && !whole(&mut e));
    assert!(e.pick_up());
    e.pose("Turn 3D Model", false, |f| f.look_from(5.0, 0.0, 0.0));
    assert!(e.doc.w > 100 && e.doc.h > 100 && whole(&mut e));
}

#[test]
fn a_model_in_a_picture_is_cut_off_at_its_edge() {
    // With a picture under it the picture stays as large as it was.
    let mut e = stage();
    let o = options(&e);
    let c = e.figure().unwrap().corners().unwrap();
    let handle = c[2] + pt(3.0 * 2.6, 3.0 * 2.6);
    pull(&mut e, &o, Button::Left, NONE, handle, handle + pt(200.0, 0.0));
    assert!(!e.doc.only_models() && (e.doc.w, e.doc.h, e.doc.at) == (300, 200, (0, 0)));
}

#[test]
fn it_is_a_model_until_an_effect_makes_a_picture_of_it() {
    let mut e = stage();
    let o = Options { primary: [0, 0, 0, 255], ..options(&e) };
    // The toolbar: one step for as long as it goes on.
    let n = e.history.steps().len();
    for i in 1..4 {
        let mut o = o.clone();
        o.model.style.outline = i as f32;
        assert!(e.tune(&o));
    }
    assert_eq!((e.history.steps().len(), e.history.now().name), (n + 1, "Change 3D Model"));
    e.pose("Turn 3D Model", true, |f| f.look_from(10.0, 0.0, 0.0));
    e.pose("Turn 3D Model", true, |f| f.look_from(20.0, 0.0, 0.0));
    assert!(!e.pose("Turn 3D Model", true, |f| f.look_from(20.0, 0.0, 0.0)));
    assert_eq!(e.history.steps().len(), n + 2);
    // Another tool on another layer leaves it alone and gets it drawn as it should be.
    e.put_down();
    e.set_active(0);
    let line = |e: &mut Editor| {
        e.press(Tool::Paintbrush, &o, pt(100.0, 100.0), Button::Left, NONE, 3.0);
        e.drag(&o, pt(200.0, 100.0), NONE, false);
        e.release(&o);
    };
    line(&mut e);
    assert!(e.undrawn().is_none() && e.doc.layers[1].figure().is_some());
    // On its own layer it is painted and stays a model.
    e.set_active(1);
    line(&mut e);
    assert!(e.doc.layers[1].figure().is_some_and(|f| f.is_painted()));
    e.undo(Tool::Paintbrush);
    assert!(e.doc.layers[1].figure().is_some_and(|f| !f.is_painted()) && e.open().is_none());
    // What an effect makes of it is none any more, until that is undone.
    assert_eq!(e.doc.active, 1);
    let px = e.subject().affected(&crate::effect::Effect::Square { radius: 3.0, boost: 0.0 }, &Stop::default()).unwrap();
    e.set_pixels("Blur", px);
    assert!(e.doc.layers[1].figure().is_none() && e.doc.layers[1].model.is_none());
    assert!(!e.pick_up());
    assert!(e.drawn_over());
    e.undo(Tool::Paintbrush);
    assert!(e.doc.layers[1].figure().is_some() && !e.drawn_over());
    e.redo(Tool::Model);
    assert!(e.doc.active == 1 && e.figure().is_none());
    e.undo(Tool::Model);
    assert_eq!(e.figure().unwrap().pose.turn, 20.0);
    // A click on it goes to its layer, whichever one was worked on.
    e.put_down();
    e.set_active(0);
    e.press(Tool::Model, &o, pt(150.0, 100.0), Button::Left, NONE, 3.0);
    e.release(&o);
    assert_eq!((e.doc.active, e.figure().is_some()), (1, true));
    // Two of them, and each is turned for itself.
    e.duplicate_layer();
    assert!(e.pick_up() && e.doc.active == 2);
    e.pose("Turn 3D Model", false, |f| f.look_from(90.0, 0.0, 0.0));
    assert_eq!([1, 2].map(|i| e.doc.layers[i].figure().unwrap().pose.turn), [20.0, 90.0]);
    e.put_down();
    let px = e.doc.layers[2].px.clone();
    e.flatten();
    assert!(e.doc.layers[0].model.is_none() && !extent(&px).is_empty());
    assert!(!e.pick_up());
}

#[test]
fn it_goes_along_with_the_picture() {
    let mut e = stage();
    e.pose("Turn 3D Model", false, |f| {
        f.look_from(-35.0, 25.0, 10.0);
        f.fit((300, 200));
    });
    let all = [Turn::FlipAcross, Turn::Right, Turn::FlipDown, Turn::Left, Turn::Half, Turn::FlipAcross, Turn::Left];
    for t in all {
        e.turn(t);
        assert!(e.undrawn().is_none(), "{t:?}");
        assert!(drawn_afresh(e.doc.layer()), "{t:?}");
    }
    e.turn_layer(Turn::FlipDown);
    assert!(e.undrawn().is_none() && drawn_afresh(e.doc.layer()));
    e.canvas_size(400, 300, 96.0, (2, 1), WHITE);
    assert!(e.undrawn().is_none() && drawn_afresh(e.doc.layer()));
    // Larger: the same, but sharp, not the old pixels made larger.
    e.resize(800, 600, 96.0, Sampling::Bicubic, false);
    let blown_up = e.doc.layer().px.clone();
    assert!(e.undrawn().is_some());
    e.sharpen();
    assert!(drawn_afresh(e.doc.layer()) && !e.doc.layer().px.is(&blown_up));
    let (a, b) = (extent(&e.doc.layer().px), extent(&blown_up));
    assert!((a.x0 - b.x0).abs() < 5 && (a.x1 - b.x1).abs() < 5 && (a.y0 - b.y0).abs() < 5 && (a.y1 - b.y1).abs() < 5, "{a:?} {b:?}");
    // Cut to a rectangle, then made wide again: what was cut off is there, as of a model it should be.
    e.doc.selection = crate::selection::Selection::rect(Rect::new(300, 200, 500, 400), e.doc.bounds()).map(Arc::new);
    e.crop();
    assert!(e.undrawn().is_none() && drawn_afresh(e.doc.layer()));
    e.canvas_size(400, 400, 96.0, (1, 1), WHITE);
    assert!(e.undrawn().is_some());
    e.sharpen();
    assert!(drawn_afresh(e.doc.layer()));
    // Stretched it is only a picture.
    e.resize(400, 300, 96.0, Sampling::Bicubic, false);
    assert!(e.doc.layer().figure().is_none());
    // Moved as pixels, all of it: it stays what it is.
    let mut e = stage();
    let o = options(&e);
    e.put_down();
    e.nudge(Tool::MovePixels, &o, 5.0, 3.0);
    assert!(e.undrawn().is_none() && drawn_afresh(e.doc.layer()));
    assert_eq!(extent(&e.doc.layer().px), Rect::new(17, 68, 293, 138));
    // Turned there too.
    let f = e.frame(Tool::MovePixels).unwrap();
    let top = f.nub(1, -1) + pt(8.0, -8.0);
    let across = f.nub(1, 1) + pt(8.0, 8.0);
    e.press(Tool::MovePixels, &o, top, Button::Right, NONE, 3.0);
    e.drag(&o, across, NONE, false);
    e.release(&o);
    if let Some(f) = e.doc.layer().figure() {
        assert!(f.pose.roll < -1.0, "{:?}", f.pose);
    } else {
        panic!("{:?}", e.history.now().name);
    }
    e.sharpen();
    assert!(drawn_afresh(e.doc.layer()));
    // A copy of it dragged off is pixels on pixels.
    let mut e = stage();
    e.put_down();
    e.press(Tool::MovePixels, &o, pt(100.0, 90.0), Button::Left, Mods { ctrl: true, ..NONE }, 3.0);
    e.drag(&o, pt(120.0, 120.0), NONE, false);
    e.release(&o);
    assert!(e.doc.layer().figure().is_none());
}

#[test]
fn a_hold_is_what_is_under_the_pointer() {
    let e = stage();
    let f = e.figure().unwrap();
    let c = f.corners().unwrap();
    assert_eq!(f.hold(c[1], false, 3.0), Hold::Nub(1));
    assert_eq!(f.hold(c[2] + pt(7.8, 7.8), false, 3.0), Hold::Move);
    assert_eq!(f.hold(pt(0.0, 0.0), false, 3.0), Hold::Spin);
    assert_eq!(f.hold(pt(150.0, 100.0), true, 3.0), Hold::Turn);
}

// ---- painting on it ----

const BLACK: Px = [0, 0, 0, 255];
const YELLOW: Px = [255, 255, 0, 255];

/// One of these colors, whatever the light does to it.
fn is(p: Px, c: Px) -> bool {
    let most = |p: Px| p[..3].iter().copied().max().unwrap().max(1) as f32;
    let (a, b) = (most(p), most(c));
    if c[..3] == [0; 3] {
        return p[3] == 255 && a < 50.0;
    }
    p[3] == 255 && (0..3).all(|i| (p[i] as f32 / a - c[i] as f32 / b).abs() < 0.25) && a > 60.0
}

/// What is in its middle and left and right of that, seen from somewhere else.
fn from(f: &Figure, turn: f32, tilt: f32) -> [Px; 3] {
    let mut f = f.clone();
    f.look_from(turn, tilt, 0.0);
    f.fit((300, 200));
    let px = f.draw((300, 200), Detail::Fine, &Stop::default()).unwrap().pixels();
    [75, 150, 225].map(|x| px[100 * 300 + x])
}

fn figure(e: &Editor) -> Figure {
    Figure::clone(e.doc.layer().figure().expect("it still is a model"))
}

fn stroke(e: &mut Editor, t: Tool, o: &Options, from: Pt, to: Pt) {
    e.press(t, o, from, Button::Left, NONE, 3.0);
    (1..=8).for_each(|i| e.drag(o, pt(from.x + (to.x - from.x) * i as f64 / 8.0, from.y + (to.y - from.y) * i as f64 / 8.0), NONE, false));
    e.release(o);
}

/// How far the two are apart, not counting a few pixels.
fn apart(a: &[Px], b: &[Px]) -> usize {
    a.iter().zip(b).filter(|(a, b)| (0..4).any(|i| a[i].abs_diff(b[i]) > 24)).count()
}

const RED_SIDE: Px = [204, 0, 0, 255];
const BLUE_TOP: Px = [0, 0, 204, 255];
const GREEN: Px = [0, 204, 0, 255];

#[test]
fn paint_goes_onto_the_surface() {
    let mut e = stage();
    let mut o = Options { primary: BLACK, ..options(&e) };
    o.tip.size = 24.0;
    e.put_down();
    let clean = e.doc.layer().px.to_pixels();
    let n = e.history.steps().len();
    stroke(&mut e, Tool::Paintbrush, &o, pt(120.0, 100.0), pt(180.0, 100.0));
    assert_eq!((e.history.steps().len(), e.history.now().name), (n + 1, "Paintbrush"));
    // It looks so at once as it does once it is drawn again.
    let now = e.doc.layer().px.to_pixels();
    assert!(e.undrawn().is_some() && e.ready());
    e.sharpen();
    assert!(apart(&now, &e.doc.layer().px.to_pixels()) < 8, "{}", apart(&now, &e.doc.layer().px.to_pixels()));
    let f = figure(&e);
    let [a, b, c] = from(&f, 0.0, 0.0);
    assert!(is(a, RED_SIDE) && is(b, BLACK) && is(c, RED_SIDE), "{a:?} {b:?} {c:?}");
    // Nothing of it came out on the other side, or ran round the edges.
    assert!(from(&f, 180.0, 0.0).iter().all(|p| is(*p, GREEN)) && from(&f, 0.0, 90.0).iter().all(|p| is(*p, BLUE_TOP)));
    // Seen a little from the side and from above it lies where it was put.
    assert!(is(from(&f, 30.0, 20.0)[1], BLACK) || is(from(&f, 20.0, 5.0)[1], BLACK));
    // Beside it there is nothing to paint on.
    let n = e.history.steps().len();
    stroke(&mut e, Tool::Paintbrush, &o, pt(20.0, 20.0), pt(200.0, 30.0));
    assert_eq!(e.history.steps().len(), n);
    // Rubbed out it has its own colors again.
    o.tip.size = 32.0;
    stroke(&mut e, Tool::Eraser, &o, pt(90.0, 100.0), pt(210.0, 100.0));
    e.sharpen();
    assert!(is(from(&figure(&e), 0.0, 0.0)[1], RED_SIDE));
    assert!(apart(&clean, &e.doc.layer().px.to_pixels()) < 8, "{}", apart(&clean, &e.doc.layer().px.to_pixels()));
    e.undo(Tool::Eraser);
    assert!(is(from(&figure(&e), 0.0, 0.0)[1], BLACK));
    e.undo(Tool::Eraser);
    assert!(!figure(&e).is_painted() && e.undrawn().is_none());
    assert_eq!(apart(&clean, &e.doc.layer().px.to_pixels()), 0);
    e.redo(Tool::Eraser);
    assert!(is(from(&figure(&e), 0.0, 0.0)[1], BLACK));
    // The Color Picker finds the color itself and not what the light makes of it.
    assert_eq!(e.pick(pt(75.0, 100.0), &o, false), Some(RED_SIDE));
    // Painted from somewhere else as well, finer or not, the first is still there.
    e.pick_up();
    e.pose("Turn 3D Model", false, |f| f.show_so((300, 200), |f| f.look_from(0.0, 90.0, 0.0)));
    e.put_down();
    o.primary = YELLOW;
    stroke(&mut e, Tool::Paintbrush, &o, pt(120.0, 100.0), pt(180.0, 100.0));
    let f = figure(&e);
    assert!(is(from(&f, 0.0, 0.0)[1], BLACK) && is(from(&f, 0.0, 90.0)[1], YELLOW));
}

#[test]
fn a_fill_goes_as_far_as_the_surface_is_even() {
    let mut e = stage();
    let mut o = Options { primary: YELLOW, tolerance: 1.0, ..options(&e) };
    e.put_down();
    let fill = |e: &mut Editor, o: &Options, m: Mods| {
        e.press(Tool::PaintBucket, o, pt(75.0, 100.0), Button::Left, m, 3.0);
        e.release(o);
        e.put_down();
        e.sharpen();
        let f = figure(e);
        [(0.0, 0.0), (180.0, 0.0), (0.0, 90.0), (0.0, -90.0)].map(|(a, b)| is(from(&f, a, b)[1], YELLOW))
    };
    assert_eq!(fill(&mut e, &o, NONE), [true, false, false, false]);
    e.undo(Tool::PaintBucket);
    o.edge = 180.0;
    assert_eq!(fill(&mut e, &o, NONE), [true; 4]);
    e.undo(Tool::PaintBucket);
    // Only what has that color, wherever it is.
    e.pick_up();
    e.pose("Turn 3D Model", false, |f| f.look_from(180.0, 0.0, 0.0));
    (o.tolerance, o.edge) = (0.1, 30.0);
    assert_eq!(fill(&mut e, &o, Mods { shift: true, ..NONE }), [false, true, false, true]);
    e.undo(Tool::PaintBucket);
    // Within what is selected it goes by what is seen.
    e.press(Tool::RectSelect, &o, pt(40.0, 80.0), Button::Left, NONE, 3.0);
    e.drag(&o, pt(110.0, 120.0), NONE, false);
    e.release(&o);
    fill(&mut e, &o, NONE);
    let [a, b, _] = from(&figure(&e), 180.0, 0.0);
    assert!(is(a, YELLOW) && is(b, GREEN));
}

#[test]
fn colors_change_all_round_it_and_pixels_where_they_are_seen() {
    let mut e = stage();
    let o = options(&e);
    e.put_down();
    e.adjust(&Adjust::InvertColors);
    let f = figure(&e);
    let (cyan, magenta) = ([51, 255, 255, 255], [255, 51, 255, 255]);
    assert!(is(from(&f, 0.0, 0.0)[1], cyan) && is(from(&f, 180.0, 0.0)[1], magenta));
    e.undo(Tool::Paintbrush);
    // Tried out and taken back it is the model it was.
    let was = figure(&e);
    let s = e.colors();
    e.try_colors(s.with(&Adjust::BlackAndWhite));
    assert!(!is(e.doc.layer().px.get(150, 100), RED_SIDE));
    e.stop_trying();
    assert!(figure(&e).same(&was) && e.undrawn().is_none());
    // With something selected only that, and what can't be seen stays.
    e.press(Tool::RectSelect, &o, pt(40.0, 80.0), Button::Left, NONE, 3.0);
    e.drag(&o, pt(110.0, 120.0), NONE, false);
    e.release(&o);
    e.adjust(&Adjust::InvertColors);
    let f = figure(&e);
    let [a, b, _] = from(&f, 0.0, 0.0);
    assert!(is(a, cyan) && is(b, RED_SIDE) && is(from(&f, 180.0, 0.0)[1], GREEN));
    e.deselect();
    // Pasted onto it, and moved.
    e.paste(40, 30, vec![YELLOW; 1200], Rect::new(130, 85, 170, 115));
    assert!(is(from(&figure(&e), 0.0, 0.0)[1], YELLOW));
    e.nudge(Tool::MovePixels, &o, 75.0, 0.0);
    let [_, b, c] = from(&figure(&e), 0.0, 0.0);
    assert!(is(b, RED_SIDE) && is(c, YELLOW), "{b:?} {c:?}");
    e.put_down();
    e.deselect();
    // Del takes all paint off, on every side.
    e.erase_selection();
    assert!(!figure(&e).is_painted() && is(from(&figure(&e), 0.0, 0.0)[2], RED_SIDE));
    let n = e.history.steps().len();
    e.erase_selection();
    assert_eq!(e.history.steps().len(), n);
    // A layer over it goes onto it.
    e.add_layer();
    let o = Options { primary: BLACK, tip: Tip { size: 24.0, ..o.tip }, ..o };
    stroke(&mut e, Tool::Paintbrush, &o, pt(100.0, 100.0), pt(200.0, 100.0));
    assert!(e.paint_below());
    assert_eq!(e.doc.layers.len(), 2);
    assert!(is(from(&figure(&e), 0.0, 0.0)[1], BLACK), "{:?}", from(&figure(&e), 0.0, 0.0));
    assert!(!e.paint_below());
    // And made a picture it looks the same.
    e.sharpen();
    let px = e.doc.layer().px.clone();
    assert!(e.flatten_model() && e.doc.layer().figure().is_none() && e.doc.layer().px.is(&px));
    assert!(!e.flatten_model());
}

// ---- saving it ----

/// Saves it and reads that back.
fn again(f: &Figure, kind: Kind, keep: Keep, sliced: bool) -> (Written, Figure) {
    let w = f.write(kind, "it", "1", &keep, &Stop::default()).unwrap();
    let s = w.back(kind, sliced, &Stop::default()).unwrap();
    assert!(sliced || s.triangles() == w.triangles);
    let looks = Looks { style: PLAIN, ..f.pose.looks };
    let g = Figure::new(Arc::new(s), (300, 200), looks);
    (w, g)
}

/// Black in the middle of the front, and a yellow top.
fn painted() -> Figure {
    let mut e = stage();
    let mut o = Options { primary: BLACK, ..options(&e) };
    o.tip.size = 24.0;
    e.put_down();
    stroke(&mut e, Tool::Paintbrush, &o, pt(120.0, 100.0), pt(180.0, 100.0));
    e.pick_up();
    e.pose("Turn 3D Model", false, |f| f.show_so((300, 200), |f| f.look_from(0.0, 90.0, 0.0)));
    e.put_down();
    o.primary = YELLOW;
    e.press(Tool::PaintBucket, &o, pt(150.0, 100.0), Button::Left, NONE, 3.0);
    e.release(&o);
    e.put_down();
    figure(&e)
}

#[test]
fn what_is_painted_is_in_every_file_that_can_have_it() {
    let f = painted();
    let there = |g: &Figure, what: &str| {
        let [a, b, c] = from(g, 0.0, 0.0);
        assert!(is(a, RED_SIDE) && is(b, BLACK) && is(c, RED_SIDE), "{what}: {a:?} {b:?} {c:?}");
        assert!(from(g, 0.0, 90.0).iter().all(|p| is(*p, YELLOW)), "{what}, above: {:?}", from(g, 0.0, 90.0));
        assert!(from(g, 180.0, 0.0).iter().all(|p| is(*p, GREEN)), "{what}, behind: {:?}", from(g, 180.0, 0.0));
    };
    there(&f, "itself");
    for kind in [Kind::ThreeMf, Kind::Obj, Kind::Ply] {
        let (w, g) = again(&f, kind, Keep { texture: 1024, ..Keep::default() }, false);
        there(&g, kind.label());
        has_size(&g.solid, if kind == Kind::Obj { [40.0, 10.0, 20.0] } else { [40.0, 20.0, 10.0] });
        assert_eq!(w.files.len(), if kind == Kind::Obj { 3 } else { 1 });
        // Without its colors it is as gray as a new one.
        let (_, g) = again(&f, kind, Keep { colors: false, ..Keep::default() }, false);
        assert!(!g.solid.colored() && from(&g, 0.0, 0.0).iter().all(|p| is(*p, GREY)), "{kind:?}");
    }
    // Also with the other side up.
    let (w, g) = again(&f, Kind::Obj, Keep { up: Up::Z, ..Keep::default() }, false);
    there(&g, "OBJ with z up");
    has_size(&g.solid, [40.0, 20.0, 10.0]);
    assert!(g.solid.up == Up::Z && w.files[0].1.starts_with(b"# thrivePaint 1, Z is up\n"));
    let (w, g) = again(&f, Kind::Stl, Keep::default(), false);
    assert!(!g.solid.colored() && w.files.len() == 1);
    has_size(&g.solid, [40.0, 20.0, 10.0]);
}

#[test]
fn a_slicer_gets_as_many_filaments_as_it_is_told() {
    let f = painted();
    // Red, black, yellow, blue that is all painted over, green: four.
    for (n, filaments) in [(4, 4), (16, 4), (3, 3), (1, 1)] {
        let (w, g) = again(&f, Kind::ThreeMf, Keep { filaments: n, ..Keep::default() }, true);
        assert_eq!(w.filaments.len(), filaments, "{:?}", w.filaments);
        // It only has those.
        assert!(colors_of(&g.solid).iter().all(|c| c.is_none_or(|c| w.filaments.contains(&c))), "{:?}", colors_of(&g.solid));
        if filaments == 4 {
            let [a, b, c] = from(&g, 0.0, 0.0);
            assert!(is(a, RED_SIDE) && is(b, BLACK) && is(c, RED_SIDE) && is(from(&g, 0.0, 90.0)[1], YELLOW) && is(from(&g, 180.0, 0.0)[1], GREEN));
        }
    }
}

#[test]
fn parts_and_numbers_stay_what_they_were() {
    // Two parts, in inches.
    let mut s = Arc::into_inner(block()).unwrap();
    s.unit = "in";
    s.groups = vec![Group { name: "Red & \"blue\"".into(), faces: 0..6 }, Group { name: "rest".into(), faces: 6..12 }];
    let mut f = Figure::new(Arc::new(s), (300, 200), flat());
    assert!(f.has_colors() && !f.is_painted());
    let (_, g) = again(&f, Kind::ThreeMf, Keep::default(), false);
    assert_eq!((g.solid.unit, g.solid.triangles()), ("in", 12));
    has_size(&g.solid, [40.0, 20.0, 10.0]);
    // STL only knows millimeters, or at least everyone takes it so.
    let (_, g) = again(&f, Kind::Stl, Keep::default(), false);
    has_size(&g.solid, [1016.0, 508.0, 254.0]);
    f.choose(Some(1));
    for kind in Kind::SAVES.into_iter().filter(|k| *k != Kind::Gltf) {
        assert_eq!(again(&f, kind, Keep::default(), false).0.triangles, 6);
        assert_eq!(again(&f, kind, Keep { whole: true, ..Keep::default() }, false).0.triangles, 12);
    }
    // Called off it doesn't end halfway.
    let stop = Stop::default();
    stop.stop();
    assert!(Kind::SAVES.iter().all(|k| f.write(*k, "it", "1", &Keep::default(), &stop).is_err()));
    assert!(f.write(Kind::Step, "it", "1", &Keep::default(), &Stop::default()).is_err());
}

#[test]
fn saving_can_be_called_off_at_any_moment() {
    let f = painted();
    for kind in Kind::SAVES {
        let t = std::time::Instant::now();
        f.write(kind, "it", "1", &Keep::default(), &Stop::default()).unwrap();
        let took = t.elapsed();
        for i in 0..40 {
            let stop = Stop::default();
            std::thread::scope(|s| {
                let it = s.spawn(|| f.write(kind, "it", "1", &Keep::default(), &stop).is_ok());
                std::thread::sleep(took * i / 40);
                stop.stop();
                it.join().unwrap();
            });
        }
    }
}

/// Files to try things on that aren't part of this: paths in THRIVEPAINT_MODELS, one after the other with `:` between.
pub(super) fn mine() -> Vec<String> {
    std::env::var("THRIVEPAINT_MODELS").map(|v| v.split(':').map(String::from).collect()).unwrap_or_default()
}

/// A ball of `n` rings, smooth.
#[cfg(feature = "gpu")]
fn ball(n: usize) -> Arc<Solid> {
    let at = |i: usize, j: usize| {
        let (a, b) = ((i as f32 / n as f32 * 180.0).to_radians(), (j as f32 / (2 * n) as f32 * 360.0).to_radians());
        format!("v {} {} {}\n", 30.0 * a.sin() * b.cos(), 30.0 * a.sin() * b.sin(), 30.0 * a.cos())
    };
    let points: String = (0..=n).flat_map(|i| (0..2 * n).map(move |j| at(i, j))).collect();
    let k = |i: usize, j: usize| i * 2 * n + j % (2 * n) + 1;
    let faces: String = (0..n).flat_map(|i| (0..2 * n).map(move |j| format!("f {} {} {} {}\n", k(i, j), k(i + 1, j), k(i + 1, j + 1), k(i, j + 1)))).collect();
    let mut s = made((points + &faces).as_bytes(), Kind::Obj).unwrap();
    s.up = Up::Z;
    Arc::new(s)
}

#[test]
#[cfg(feature = "gpu")]
fn the_card_draws_it_as_the_processor_does() {
    let Some(name) = crate::card::name() else {
        eprintln!("No graphics card to compare with.");
        return;
    };
    eprintln!("The graphics card: {name}");
    let red = Style { color: RED, own_colors: false, smooth: true, outline: 0.0 };
    let models = [("block", block(), Style { smooth: false, ..PLAIN }), ("ball", ball(24), PLAIN), ("red ball", ball(12), red), ("flat ball", ball(12), Style { smooth: false, ..PLAIN })];
    for (name, s, style) in models {
        for (i, (perspective, turn, tilt, roll, lamp, mirror)) in [(true, -45.0, 35.0, 0.0, 0.0, false), (false, 30.0, -20.0, 40.0, 15.0, false), (true, 170.0, 80.0, -30.0, -30.0, true)].into_iter().enumerate() {
            let mut f = Figure::new(s.clone(), (300, 200), Looks { style, perspective });
            f.look_from(turn, tilt, roll);
            (f.pose.lamp, f.pose.mirror) = (lamp, mirror);
            for screen in [Screen { from: pt(-20.0, 10.5), k: 0.5, size: (400, 300) }, Screen { from: pt(40.0, -60.0), k: 1.7, size: (180, 160) }] {
                let drew = super::card::DREW.load(std::sync::atomic::Ordering::Relaxed);
                let on = f.shoot(screen, false, &Stop::default()).unwrap();
                assert!(super::card::DREW.load(std::sync::atomic::Ordering::Relaxed) > drew, "{name} {i}: not on the card");
                let off = crate::card::without_card(|| f.shoot(screen, false, &Stop::default())).unwrap();
                assert!(on.size == off.size && on.from == off.from && on.k == off.k, "{name} {i}");
                let seen = |p: &Px| [0, 1, 2].map(|k| p[k] as i32 * p[3] as i32 / 255).into_iter().chain([p[3] as i32]);
                let far: Vec<i32> = on.px.iter().zip(&off.px).map(|(p, q)| seen(p).zip(seen(q)).map(|(a, b)| (a - b).abs()).max().unwrap_or(0)).collect();
                let shows = off.px.iter().filter(|p| p[3] > 0).count();
                let wrong = far.iter().filter(|v| **v > 24).count();
                let mean = far.iter().sum::<i32>() as f64 / shows.max(1) as f64;
                eprintln!("{name} {i} {screen:?}: {shows} pixels, {wrong} more than 24 off, {mean:.2} on average");
                assert!(shows > 1000 && wrong * 100 < shows && mean < 2.0, "{name} {i} {screen:?}");
            }
        }
    }
}

/// A gray box with a smaller white one on its front, colored as a 3MF colors them.
fn two_colors() -> Arc<Solid> {
    let colors = "<basematerials id=\"6\"><base name=\"a\" displaycolor=\"#808080\"/><base name=\"b\" displaycolor=\"#FFFFFF\"/></basematerials>";
    let body = format!("<object id=\"1\" pid=\"6\" pindex=\"0\">{}</object>", mesh([40.0, 20.0, 10.0], |_| String::new()));
    let front = format!("<object id=\"2\" pid=\"6\" pindex=\"1\">{}</object>", mesh([6.0, 4.0, 4.0], |_| String::new()));
    let mut s = made(&threemf(&format!("{colors}{body}{front}"), "<item objectid=\"1\"/><item objectid=\"2\" transform=\"1 0 0 0 1 0 0 0 1 17 -4 3\"/>", &[]), Kind::ThreeMf).unwrap();
    s.up = Up::Z;
    Arc::new(s)
}

const GRAY_TONE: Px = [128, 128, 128, 255];

/// How the two layers it was split into stand.
fn both(e: &Editor) -> [Pose; 2] {
    [1, 2].map(|i| e.doc.layers[i].figure().expect("still a model").pose)
}

/// Each as the other, but for the color it shows and how it looks.
fn as_one([mut a, b]: [Pose; 2]) -> bool {
    (a.only, a.looks) = (b.only, b.looks);
    a == b
}

#[test]
fn its_colors_become_layers_that_turn_and_move_as_one() {
    let mut e = Editor::new(Document::new(300, 200, WHITE), "New Image");
    e.add_model("box".into(), Figure::new(two_colors(), (300, 200), flat()));
    e.pose("Look From the Front", false, |f| f.show_so((300, 200), |f| f.look_from(0.0, 0.0, 0.0)));
    e.sharpen();
    let whole = e.doc.layer().px.to_pixels();
    assert_eq!(e.split_colors(), 2);
    let o = options(&e);
    e.sharpen();
    let names: Vec<&str> = e.doc.layers[1..].iter().map(|l| l.name.as_str()).collect();
    assert_eq!((names, e.doc.active, e.history.now().name), (vec!["Gray", "White"], 2, "Split into Layers by Color"));
    assert!(as_one(both(&e)) && both(&e).map(|p| p.only) == [Some(GRAY_TONE), Some(WHITE)]);
    // Each shows its own color, the white box hides the gray behind it, and together they are what it was.
    let (gray, white) = (e.doc.layers[1].px.to_pixels(), e.doc.layers[2].px.to_pixels());
    let off = |a: Px, b: Px| (0..4).any(|k| a[k].abs_diff(b[k]) > 40);
    let (mut grays, mut whites, mut wrong, mut light) = (0, 0, 0, [0u64; 2]);
    for i in 0..whole.len() {
        let (g, w, all) = (gray[i], white[i], whole[i]);
        if w[3] == 255 {
            (whites, light[1]) = (whites + 1, light[1] + w[0] as u64);
            wrong += (off(w, all) || g[3] > 40) as usize;
        }
        if g[3] == 255 {
            (grays, light[0]) = (grays + 1, light[0] + g[0] as u64);
            wrong += off(g, all) as usize;
        }
        wrong += (all[3] == 255 && g[3] == 0 && w[3] == 0) as usize;
    }
    assert!(grays > 10_000 && whites > 500 && wrong <= 4 && light[1] / whites > light[0] / grays + 60, "{grays} {whites} {wrong} {light:?}");
    // Seen from behind, both are: the white box is hidden.
    e.pose("Look From the Back", false, |f| f.show_so((300, 200), |f| f.look_from(180.0, 0.0, 0.0)));
    assert!(both(&e)[0].turn == 180.0 && as_one(both(&e)), "{:?}", both(&e));
    e.sharpen();
    assert!(extent(&e.doc.layers[2].px).is_empty() && !extent(&e.doc.layers[1].px).is_empty());
    assert!(drawn_afresh(&e.doc.layers[1]) && drawn_afresh(&e.doc.layers[2]));
    e.undo(Tool::Model);
    assert!(both(&e).map(|p| p.turn) == [0.0, 0.0]);
    // Taken by the hand where it is gray, both move.
    let at = both(&e)[0].at;
    pull(&mut e, &o, Button::Left, Mods { ctrl: true, ..NONE }, pt(60.0, 100.0), pt(67.0, 120.0));
    assert_eq!((e.doc.active, both(&e).map(|p| p.at)), (1, [at + pt(7.0, 20.0); 2]));
    assert!(e.undrawn().is_none() && drawn_afresh(&e.doc.layers[2]));
    // And turned with the hand.
    pull(&mut e, &o, Button::Left, NONE, pt(60.0, 100.0), pt(120.0, 100.0));
    assert!(both(&e)[0].turn != 0.0 && as_one(both(&e)) && e.history.now().name == "Turn 3D Model");
    // The Layer menu's flip, done to one of them, is done to both.
    e.turn_layer(Turn::FlipAcross);
    assert!(both(&e)[0].mirror && as_one(both(&e)), "{:?}", both(&e));
    e.sharpen();
    assert!(drawn_afresh(&e.doc.layers[1]) && drawn_afresh(&e.doc.layers[2]));
    // One color for one of them stays its own.
    e.set_active(2);
    let red = Looks { style: Style { color: RED, own_colors: false, ..flat().style }, ..flat() };
    e.pick_up();
    assert!(e.tune(&Options { model: red, ..o.clone() }));
    let [a, b] = both(&e);
    assert!(as_one([a, b]) && a.looks.style.own_colors && !b.looks.style.own_colors);
    e.sharpen();
    let x = extent(&e.doc.layers[2].px);
    assert_eq!(most(e.doc.layers[2].px.get((x.x0 + x.x1) / 2, (x.y0 + x.y1) / 2)), Some(0));
    // Painted on one, both are: what shows of it is on the other.
    e.set_active(1);
    let x = extent(&e.doc.layers[1].px);
    let y = (x.y0 + x.y1) as f64 / 2.0;
    stroke(&mut e, Tool::Paintbrush, &o, pt(x.x0 as f64 + 10.0, y), pt(x.x1 as f64 - 10.0, y));
    assert!([1, 2].map(|i| e.doc.layers[i].figure().unwrap().is_painted()) == [true; 2] && as_one(both(&e)));
    e.undo(Tool::Paintbrush);
    assert!([1, 2].map(|i| e.doc.layers[i].figure().unwrap().is_painted()) == [false; 2]);
    e.set_active(2);
    e.pick_up();
    // Changed in shape, they all are.
    if super::shape::tests::there() {
        let before = e.figure().unwrap().solid.clone();
        let m = super::shape::Move::turn([0.0, 0.0, 1.0], 90.0).standing(e.figure().unwrap());
        assert!(e.reshape("Rotate 3D Model 90°", super::shape::Op::Move(m)));
        while e.working().is_some() {
            e.collect();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let [a, b] = [1, 2].map(|i| e.doc.layers[i].figure().unwrap().clone());
        assert!(Arc::ptr_eq(&a.solid, &b.solid) && !Arc::ptr_eq(&a.solid, &before) && as_one([a.pose, b.pose]));
    }
    // Once is all there is to it, and a model of one color has nothing to split.
    assert_eq!(e.split_colors(), 0);
    assert_eq!(stage().split_colors(), 0);
}

/// Saved, the layers a model was split into by color are one model again, each color of its file as the layer
/// that shows it has it, whichever of them is picked.
#[test]
fn its_color_layers_are_saved_as_one_model_in_their_colors() {
    let mut e = Editor::new(Document::new(300, 200, WHITE), "New Image");
    e.add_model("box".into(), Figure::new(two_colors(), (300, 200), flat()));
    // Not split, it is saved as it is.
    assert!(Arc::ptr_eq(&e.model_to_save().unwrap(), e.model().unwrap().1));
    assert_eq!(e.split_colors(), 2);
    let o = options(&e);
    let (pink, green): (Px, Px) = ([230, 40, 140, 255], [30, 180, 90, 255]);
    let one_color = |e: &mut Editor, layer: usize, c: Px| {
        e.set_active(layer);
        e.pick_up();
        let looks = Looks { style: Style { color: c, own_colors: false, ..flat().style }, ..flat() };
        assert!(e.tune(&Options { model: looks, ..o.clone() }));
    };
    // The colors of the triangles as they stand in the file, and the filaments it asks for.
    let saved = |e: &Editor| {
        let f = e.model_to_save().unwrap();
        assert!(f.pose.only.is_none() && f.has_colors());
        let w = f.write(Kind::ThreeMf, "t", "0", &Keep::default(), &Stop::default()).unwrap();
        let back = w.back(Kind::ThreeMf, false, &Stop::default()).unwrap();
        let mut filaments = w.filaments.clone();
        filaments.sort();
        (back.faces.iter().map(|f| back.tone(f.look as usize)).collect::<Vec<Px>>(), filaments)
    };
    let (body, front) = (12, 12);
    // The body's layer in pink; the front's keeps the white of its file.
    one_color(&mut e, 1, pink);
    for layer in [1, 2] {
        e.set_active(layer);
        let mut both = vec![pink, WHITE];
        both.sort();
        assert_eq!(saved(&e), ([vec![pink; body], vec![WHITE; front]].concat(), both), "{layer}");
    }
    // And the front's in green, hidden or not.
    one_color(&mut e, 2, green);
    let mut both = vec![pink, green];
    both.sort();
    for (layer, shown) in [(1, true), (2, true), (2, false)] {
        e.set_active(layer);
        e.set_layer(2, "Hide Layer", |l| l.visible = shown);
        assert_eq!(saved(&e), ([vec![pink; body], vec![green; front]].concat(), both.clone()), "{layer} {shown}");
    }
}

#[cfg(feature = "gpu")]
#[test]
fn the_card_hides_what_the_processor_hides() {
    if crate::card::name().is_none() {
        eprintln!("No graphics card to compare with.");
        return;
    }
    let s = two_colors();
    for (only, turn, tilt) in [(GRAY_TONE, -30.0, 20.0), (WHITE, -30.0, 20.0), (WHITE, 160.0, 10.0)] {
        let mut f = Figure::new(s.clone(), (300, 200), Looks::default());
        f.look_from(turn, tilt, 0.0);
        f.pose.only = Some(only);
        let screen = Screen { from: pt(-20.0, 10.5), k: 0.5, size: (400, 300) };
        let on = f.shoot(screen, false, &Stop::default()).unwrap();
        let off = crate::card::without_card(|| f.shoot(screen, false, &Stop::default())).unwrap();
        let seen = |p: &Px| [0, 1, 2].map(|k| p[k] as i32 * p[3] as i32 / 255).into_iter().chain([p[3] as i32]);
        let far: Vec<i32> = on.px.iter().zip(&off.px).map(|(p, q)| seen(p).zip(seen(q)).map(|(a, b)| (a - b).abs()).max().unwrap_or(0)).collect();
        let shows = off.px.iter().filter(|p| p[3] > 0).count();
        let wrong = far.iter().filter(|v| **v > 24).count();
        eprintln!("{only:?} from {turn}°: {shows} pixels, {wrong} more than 24 off");
        assert!(wrong * 100 <= shows && (turn > 90.0) == (shows == 0), "{only:?} {turn}");
    }
}
