//! 3MF: a ZIP with XML in it. The slicers (Bambu Studio, OrcaSlicer, PrusaSlicer) put the model
//! into files of their own inside it, and what color each part has into notes beside it.

use super::{hex, number, xml, zip::Zip, Group, Look, Model, More, Place, Px, Skin, P3};
use crate::effect::Stop;
use std::{collections::HashMap, rc::Rc};

/// Who colors a triangle, and with which of theirs at each corner.
type From3 = (u32, [u32; 3]);

#[derive(Default)]
struct Object {
    points: Vec<P3>,
    faces: Vec<([u32; 3], Option<From3>)>,
    /// What was painted on single faces in the slicer, in its own writing.
    paint: HashMap<u32, Box<[u8]>>,
    parts: Vec<(Option<String>, u32, Place)>,
    like: Option<From3>,
    hidden: bool,
}

enum Stuff {
    Colors(Vec<Px>),
    Skin(u32, Vec<[f32; 2]>),
    /// Several at once: what the first of them says.
    Mix(u32, Vec<u32>),
}

#[derive(Default)]
struct File {
    objects: HashMap<u32, Rc<Object>>,
    stuff: HashMap<u32, Stuff>,
    pictures: HashMap<u32, String>,
    items: Vec<(Option<String>, u32, Place)>,
    unit: &'static str,
}

/// What the slicer wrote beside it.
#[derive(Default)]
struct Notes {
    filaments: Vec<Px>,
    /// By the object and the part in it, 0 for all of it: which filament, counted from 1.
    which: HashMap<(u32, u32), usize>,
    /// Parts that only change settings, or leave a hole.
    hidden: Vec<(u32, u32)>,
    /// Parts as runs of triangles, the way PrusaSlicer does it.
    runs: HashMap<u32, Vec<(u32, u32, usize, bool)>>,
    /// Name, and which objects stand on it: which one, and the how manieth of its copies.
    plates: Vec<(String, Vec<(u32, u32)>)>,
}

pub fn read(d: &[u8], stop: &Stop) -> Result<Model, String> {
    read_as(d, None, stop)
}

/// `sliced`: only with what a slicer sees of its colors, which are these filaments.
pub fn read_as(d: &[u8], sliced: Option<&[Px]>, stop: &Stop) -> Result<Model, String> {
    let z = Zip::open(d)?;
    let main = z.get("_rels/.rels").and_then(|r| {
        let r = xml::utf8(r);
        let to = xml::tags(&r).find(|t| t.word("Type").is_some_and(|t| t.ends_with("/3dmodel"))).and_then(|t| t.word("Target").map(String::from));
        to
    });
    let main = main.filter(|m| z.get(m).is_some()).or_else(|| z.names().find(|n| n.eq_ignore_ascii_case("3D/3dmodel.model")).map(String::from)).ok_or("there is no model in it")?;
    let mut notes = notes(&z);
    sliced.iter().for_each(|s| notes.filaments = s.to_vec());
    let mut b = Builder { files: HashMap::new(), notes, sliced: sliced.is_some(), skins: HashMap::new(), looks: HashMap::new(), z, stop, m: Model::default(), room: crate::files::memory() / 200, puts: 0 };
    b.m.look(Look::default());
    let file = b.file(&main)?;
    b.m.unit = file.unit;
    // Copies of one object are told apart by how many of it came before.
    let mut seen: HashMap<u32, u32> = HashMap::new();
    let plated = b.notes.plates.len() > 1;
    let mut items: Vec<(usize, &(Option<String>, u32, Place))> = file.items.iter().map(|i| {
        let nth = seen.entry(i.1).or_insert(0);
        let on = b.notes.plates.iter().position(|p| p.1.contains(&(i.1, *nth))).unwrap_or(b.notes.plates.len());
        *nth += 1;
        (if plated { on } else { 0 }, i)
    }).collect();
    items.sort_by_key(|i| i.0);
    let mut ends: Vec<(usize, u32)> = vec![];
    for (plate, (path, id, place)) in items {
        b.put(path.as_deref().unwrap_or(&main), *id, place, (*id, 0), 0)?;
        match ends.last_mut().filter(|e| e.0 == plate) {
            Some(e) => e.1 = b.m.faces.len() as u32,
            None => ends.push((plate, b.m.faces.len() as u32)),
        }
    }
    let mut m = b.m;
    if plated {
        let mut from = 0;
        for (plate, to) in ends {
            let name = b.notes.plates.get(plate).map_or("On no plate".into(), |p| if p.0.is_empty() { format!("Plate {}", plate + 1) } else { format!("Plate {}: {}", plate + 1, p.0) });
            m.groups.push(Group { name, faces: from..to });
            from = to;
        }
        m.groups.retain(|g| !g.faces.is_empty());
    }
    if m.faces.is_empty() {
        return Err("there is no model in it, only what a printer needs".into());
    }
    Ok(m)
}

struct Builder<'a> {
    z: Zip<'a>,
    files: HashMap<String, Rc<File>>,
    notes: Notes,
    sliced: bool,
    skins: HashMap<(String, u32), Option<std::sync::Arc<Skin>>>,
    looks: HashMap<(String, u32, Option<Px>), u32>,
    stop: &'a Stop,
    m: Model,
    /// How many faces there is memory for.
    room: u64,
    /// How often something was put somewhere: objects made of each other can go on without end.
    puts: u32,
}

impl Builder<'_> {
    fn file(&mut self, name: &str) -> Result<Rc<File>, String> {
        let name = name.trim_start_matches('/').to_ascii_lowercase();
        if let Some(f) = self.files.get(&name) {
            return Ok(f.clone());
        }
        let d = self.z.get(&name).ok_or("a part of the file is missing")?;
        let f = Rc::new(parse(&xml::utf8(d), self.stop)?);
        self.files.insert(name, f.clone());
        Ok(f)
    }

    fn plain(&mut self, color: Option<Px>) -> u32 {
        let Some(c) = color else { return 0 };
        let m = &mut self.m;
        *self.looks.entry((String::new(), 0, Some(c))).or_insert_with(|| m.look(Look { color: Some(c), skin: None }))
    }

    fn skin(&mut self, file: &File, name: &str, id: u32) -> u32 {
        let skin = self.skins.entry((name.into(), id)).or_insert_with(|| self.z.get(file.pictures.get(&id)?).and_then(|d| Skin::read(&d))).clone();
        let m = &mut self.m;
        *self.looks.entry((name.into(), id, None)).or_insert_with(|| m.look(Look { color: Some(super::WHITE), skin }))
    }

    /// What a triangle looks like by what the file itself says: which look, and more.
    fn wears(&mut self, file: &File, name: &str, (by, at): From3, deep: u32) -> Option<(u32, More)> {
        match file.stuff.get(&by)? {
            Stuff::Colors(c) => {
                let of = at.map(|i| c.get(i as usize).copied().unwrap_or(super::WHITE));
                if of[0] == of[1] && of[1] == of[2] {
                    Some((self.plain(Some(of[0])), More::default()))
                } else {
                    Some((self.plain(Some(super::WHITE)), More { tint: Some(of), ..More::default() }))
                }
            }
            Stuff::Skin(id, uv) => {
                let uv = at.map(|i| uv.get(i as usize).copied().unwrap_or_default());
                Some((self.skin(file, name, *id), More { uv: Some(uv), ..More::default() }))
            }
            Stuff::Mix(of, which) if deep < 4 => {
                let at = at.map(|i| which.get(i as usize).copied().unwrap_or(0));
                self.wears(file, name, (*of, at), deep + 1)
            }
            Stuff::Mix(..) => None,
        }
    }

    /// Puts an object there with all that belongs to it. `of`: what the slicer's notes call it.
    fn put(&mut self, name: &str, id: u32, place: &Place, of: (u32, u32), deep: u32) -> Result<(), String> {
        if self.stop.on() {
            return Err("stopped".into());
        }
        self.puts += 1;
        if self.puts > 1 << 20 {
            return Err("the file is damaged".into());
        }
        let file = self.file(name)?;
        let Some(o) = file.objects.get(&id).cloned() else { return Ok(()) };
        if o.hidden || deep > 16 || self.notes.hidden.contains(&of) {
            return Ok(());
        }
        for (path, id, p) in &o.parts {
            let of = if deep == 0 { (of.0, *id) } else { of };
            self.put(path.as_deref().unwrap_or(name), *id, &p.then(place), of, deep + 1)?;
        }
        if (self.m.faces.len() + o.faces.len()) as u64 > self.room {
            return Err("it has more in it than there is memory for".into());
        }
        let first = self.m.points.len() as u32;
        self.m.points.extend(o.points.iter().map(|p| place.at(*p)));
        let filament = |n: &Notes, i: usize| if n.filaments.is_empty() && n.which.is_empty() { None } else { n.filaments.get(i.max(1) - 1).copied() };
        let base = self.notes.which.get(&of).or(self.notes.which.get(&(of.0, 0))).copied().unwrap_or(1);
        let whole = filament(&self.notes, base);
        let runs = self.notes.runs.get(&of.0).cloned().unwrap_or_default();
        let own = self.plain(whole);
        for (i, (p, by)) in o.faces.iter().enumerate() {
            let i = i as u32;
            let run = runs.iter().find(|r| (r.0..=r.1).contains(&i));
            if run.is_some_and(|r| r.3) {
                continue;
            }
            let p = p.map(|k| if k as usize >= o.points.len() { u32::MAX } else { k + first });
            let says = by.is_some() && !self.sliced;
            let by = by.or(o.like).filter(|_| !self.sliced);
            let mut look = match run.filter(|r| r.2 > 0) {
                Some(r) => {
                    let c = filament(&self.notes, r.2);
                    self.plain(c)
                }
                None => own,
            };
            // Who writes both says with the first exactly what the second says in a few filaments.
            if let Some(paint) = o.paint.get(&i).filter(|_| !says && p.iter().all(|k| *k != u32::MAX)) {
                self.painted(p, look, paint);
                continue;
            }
            let mut more = More::default();
            if let Some((l, m)) = by.and_then(|by| self.wears(&file, name, by, 0)) {
                (look, more) = (l, m);
            }
            self.m.face(p, look, more);
        }
        Ok(())
    }

    /// A face that is cut up, each piece with its own filament. The writing is read from its end.
    fn painted(&mut self, p: [u32; 3], own: u32, paint: &[u8]) {
        let mut signs = paint.iter().rev().filter_map(|b| (*b as char).to_digit(16));
        let mut open = vec![p];
        // A face that is cut comes before its pieces, and those the last one first.
        while let Some(t) = open.pop() {
            let s = signs.next().unwrap_or(0);
            let (cuts, rest) = (s & 3, s >> 2);
            if cuts == 0 {
                // From the third on it goes on in the next sign, and again as long as that is full.
                let mut n = rest;
                if rest == 3 {
                    loop {
                        let more = signs.next().unwrap_or(0);
                        n += more;
                        if more < 15 {
                            break;
                        }
                    }
                }
                let look = if n == 0 { own } else {
                    let c = self.notes.filaments.get(n as usize - 1).copied().unwrap_or(SPARE[(n as usize - 1) % SPARE.len()]);
                    self.plain(Some(c))
                };
                self.m.face(t, look, More::default());
                continue;
            }
            if self.m.points.len() > u32::MAX as usize - 8 || open.len() > 200 {
                return;
            }
            let k = rest as usize % 3;
            let [a, b, c] = [t[k], t[(k + 1) % 3], t[(k + 2) % 3]];
            let mut half = |a: u32, b: u32| {
                let (p, q) = (self.m.points[a as usize], self.m.points[b as usize]);
                self.m.points.push(std::array::from_fn(|i| (p[i] + q[i]) / 2.0));
                self.m.points.len() as u32 - 1
            };
            let pieces = match cuts {
                1 => {
                    let m = half(b, c);
                    vec![[a, b, m], [m, c, a]]
                }
                2 => {
                    let (m, n) = (half(a, b), half(c, a));
                    vec![[a, m, n], [m, b, n], [b, c, n]]
                }
                _ => {
                    let (m, n, o) = (half(a, b), half(b, c), half(c, a));
                    vec![[a, m, o], [m, b, n], [n, c, o], [m, n, o]]
                }
            };
            open.extend(pieces);
        }
    }
}

/// For filaments that the file doesn't name.
const SPARE: [Px; 4] = [[0, 150, 136, 255], [244, 180, 60, 255], [210, 70, 60, 255], [90, 110, 200, 255]];

fn place(s: Option<&str>) -> Place {
    let mut v = s.unwrap_or_default().split_whitespace().map(|w| w.parse::<f64>().unwrap_or(0.0));
    if s.is_none() { Place::HERE } else { Place(std::array::from_fn(|_| v.next().unwrap_or(0.0))) }
}

fn parse(d: &[u8], stop: &Stop) -> Result<File, String> {
    let mut f = File { unit: "mm", ..File::default() };
    let (mut now, mut id) = (Object::default(), 0);
    let mut stuff: Option<(u32, Stuff)> = None;
    let mut mixed: Vec<u32> = vec![];
    for (i, t) in xml::tags(d).enumerate() {
        if i % 65536 == 0 && stop.on() {
            return Err("stopped".into());
        }
        if t.opens {
            match t.name {
                b"vertex" => {
                    let mut p = [f32::NAN; 3];
                    t.attributes().filter(|(k, _)| k.len() == 1 && (b'x'..=b'z').contains(&k[0])).for_each(|(k, v)| p[(k[0] - b'x') as usize] = number(v.trim_ascii()).unwrap_or(f32::NAN));
                    now.points.push(p);
                }
                b"triangle" => {
                    let (mut p, mut by, mut at) = ([u32::MAX; 3], None, [None; 3]);
                    for (k, v) in t.attributes() {
                        let n = || std::str::from_utf8(v).ok().and_then(|v| v.trim().parse::<u32>().ok());
                        match k {
                            b"v1" | b"v2" | b"v3" => p[(k[1] - b'1') as usize] = n().unwrap_or(u32::MAX),
                            b"p1" | b"p2" | b"p3" => at[(k[1] - b'1') as usize] = n(),
                            b"pid" => by = n(),
                            b"paint_color" | b"mmu_segmentation" if !v.is_empty() => drop(now.paint.insert(now.faces.len() as u32, v.into())),
                            _ => {}
                        }
                    }
                    // Without a first one it looks like the rest of the object.
                    let from = at[0].and_then(|a| Some((by.or(now.like.map(|l| l.0))?, [a, at[1].unwrap_or(a), at[2].unwrap_or(a)])));
                    now.faces.push((p, from));
                }
                b"object" => {
                    id = t.whole("id").unwrap_or(0);
                    let hidden = matches!(t.word("type"), Some("support" | "solidsupport"));
                    let like = t.whole("pid").map(|by| (by, [t.whole("pindex").unwrap_or(0); 3]));
                    now = Object { like, hidden, ..Object::default() };
                }
                b"component" => now.parts.push((t.word("path").map(String::from), t.whole("objectid").unwrap_or(0), place(t.word("transform")))),
                b"item" => f.items.push((t.word("path").map(String::from), t.whole("objectid").unwrap_or(0), place(t.word("transform")))),
                b"model" => {
                    f.unit = match t.word("unit") {
                        Some("inch") => "in",
                        Some("foot") => "ft",
                        Some("centimeter") => "cm",
                        Some("meter") => "m",
                        Some("micron") => "µm",
                        _ => "mm",
                    }
                }
                b"basematerials" | b"colorgroup" => stuff = t.whole("id").map(|i| (i, Stuff::Colors(vec![]))),
                b"texture2dgroup" => stuff = t.whole("id").map(|i| (i, Stuff::Skin(t.whole("texid").unwrap_or(0), vec![]))),
                b"compositematerials" => {
                    mixed = t.word("matindices").unwrap_or_default().split_whitespace().filter_map(|v| v.parse().ok()).collect();
                    stuff = t.whole("id").map(|i| (i, Stuff::Mix(t.whole("matid").unwrap_or(0), vec![])));
                }
                b"multiproperties" => stuff = t.whole("id").map(|i| (i, Stuff::Mix(t.word("pids").and_then(|p| p.split_whitespace().next()?.parse().ok()).unwrap_or(0), vec![]))),
                b"base" | b"color" => {
                    if let Some((_, Stuff::Colors(c))) = &mut stuff {
                        c.push(t.word("displaycolor").or(t.word("color")).and_then(hex).unwrap_or(super::WHITE));
                    }
                }
                b"tex2coord" => {
                    if let Some((_, Stuff::Skin(_, uv))) = &mut stuff {
                        uv.push(["u", "v"].map(|k| t.get(k).and_then(number).unwrap_or(0.0)));
                    }
                }
                b"composite" | b"multi" => {
                    if let Some((_, Stuff::Mix(_, which))) = &mut stuff {
                        // Of a mixture what there is most of.
                        let list = |k: &str| t.word(k).unwrap_or_default().split_whitespace().filter_map(|v| v.parse::<f32>().ok()).collect::<Vec<f32>>();
                        let parts = list("values");
                        let most = (0..parts.len()).max_by(|a, b| parts[*a].total_cmp(&parts[*b])).unwrap_or(0);
                        which.push(if t.name == b"multi" { list("pindices").first().map_or(0, |v| *v as u32) } else { mixed.get(most).copied().unwrap_or(0) });
                    }
                }
                b"texture2d" => drop(t.whole("id").map(|i| f.pictures.insert(i, t.word("path").unwrap_or_default().into()))),
                _ => {}
            }
        }
        if t.closes {
            match t.name {
                b"object" => drop(f.objects.insert(id, Rc::new(std::mem::take(&mut now)))),
                b"basematerials" | b"colorgroup" | b"texture2dgroup" | b"compositematerials" | b"multiproperties" => {
                    if let Some((i, s)) = stuff.take() {
                        f.stuff.insert(i, s);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(f)
}

/// Colors as a slicer lists them: `"filament_colour": ["#FFFFFF", "#000000"]` in one file,
/// `; filament_colour = #FFFFFF;#000000` in the other.
fn colors(z: &Zip) -> Vec<Px> {
    let of = |text: &str, key: &str, end: char| -> Option<Vec<Px>> {
        let rest = &text[text.find(key)? + key.len()..];
        let part = &rest[..rest.find(end).unwrap_or(rest.len())];
        let all: Vec<Px> = part.split(['"', ';', ',', '=', ' ', '[', '\r', '\n', ':']).filter(|w| w.starts_with('#')).filter_map(hex).collect();
        (!all.is_empty()).then_some(all)
    };
    let get = |name: &str| z.get(name).map(|d| String::from_utf8_lossy(&d).into_owned());
    if let Some(t) = get("Metadata/project_settings.config") {
        if let Some(c) = of(&t, "\"filament_colour\"", ']') {
            return c;
        }
    }
    get("Metadata/Slic3r_PE.config").and_then(|t| of(&t, "; extruder_colour", '\n').or_else(|| of(&t, "; filament_colour", '\n'))).unwrap_or_default()
}

fn notes(z: &Zip) -> Notes {
    let mut n = Notes { filaments: colors(z), ..Notes::default() };
    let hides = |v: &str| !matches!(v, "normal_part" | "ModelPart" | "");
    let names = ["Metadata/model_settings.config", "Metadata/Slic3r_PE_model.config"];
    let Some(d) = names.iter().find_map(|f| z.get(f)) else { return n };
    let d = xml::utf8(d);
    let (mut object, mut part) = (0, 0);
    let mut run: Option<(u32, u32, usize, bool)> = None;
    let mut plate: Option<(String, Vec<(u32, u32)>)> = None;
    let mut on = (None, None);
    for t in xml::tags(&d) {
        if t.opens {
            match t.name {
                b"object" => (object, part) = (t.whole("id").unwrap_or(0), 0),
                b"part" => {
                    part = t.whole("id").unwrap_or(0);
                    if t.word("subtype").is_some_and(hides) {
                        n.hidden.push((object, part));
                    }
                }
                b"volume" => run = Some((t.whole("firstid").unwrap_or(0), t.whole("lastid").unwrap_or(0), 0, false)),
                b"plate" => plate = Some(Default::default()),
                b"model_instance" => on = (None, None),
                b"metadata" => {
                    let v = t.word("value").unwrap_or_default();
                    match (t.word("key").unwrap_or_default(), &mut plate) {
                        ("extruder", None) => {
                            let i = v.trim().parse().unwrap_or(0);
                            match &mut run {
                                Some(r) => r.2 = i,
                                None if i > 0 => drop(n.which.insert((object, part), i)),
                                None => {}
                            }
                        }
                        ("volume_type", _) => run.iter_mut().for_each(|r| r.3 = hides(v)),
                        ("plater_name", Some(p)) => p.0 = xml::plain(v),
                        ("object_id", Some(_)) => on.0 = v.trim().parse().ok(),
                        ("instance_id", Some(_)) => on.1 = v.trim().parse().ok(),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if t.closes {
            match t.name {
                b"object" | b"part" => part = 0,
                b"volume" => run.take().into_iter().for_each(|r| n.runs.entry(object).or_default().push(r)),
                b"plate" => n.plates.extend(plate.take()),
                b"model_instance" => {
                    if let (Some(p), (Some(o), Some(i))) = (&mut plate, on) {
                        p.1.push((o, i));
                    }
                }
                _ => {}
            }
        }
    }
    n
}
