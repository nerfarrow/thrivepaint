//! Writes what Paint.NET 5.1 writes: the same objects, in the same order, under the same numbers.

use crate::blend::BlendMode;
use crate::document::Document;
use flate2::write::GzEncoder;
use flate2::Compression;
use rayon::prelude::*;
use std::io::Write;

/// The version written into the file. Paint.NET looks its own classes up by it, and it has to
/// be one that existed; 5.1's layout is also what 5.2 reads and writes.
const VERSION: [i32; 4] = [5, 100, 9082, 35298];
const PIECE: usize = 262_144;
const PAIR: &str = "System.Collections.Generic.KeyValuePair`2[[System.String, mscorlib, Version=4.0.0.0, \
                    Culture=neutral, PublicKeyToken=b77a5c561934e089],[System.String, mscorlib, Version=4.0.0.0, \
                    Culture=neutral, PublicKeyToken=b77a5c561934e089]]";
const THUMB: u32 = 256;

pub fn write(doc: &Document) -> Vec<u8> {
    let (tw, th, px) = doc.thumb(None, THUMB);
    let thumb = crate::files::png_bytes(tw, th, &px, None);
    let [a, b, c, d] = VERSION;
    let xml = format!(
        "<pdnImage width=\"{}\" height=\"{}\" layers=\"{}\" savedWithVersion=\"{a}.{b}.{c}.{d}\"><custom><thumb png=\"{}\" /></custom></pdnImage>",
        doc.w,
        doc.h,
        doc.layers.len(),
        base64(&thumb)
    );
    let mut out = b"PDN3".to_vec();
    out.extend(&(xml.len() as u32).to_le_bytes()[..3]);
    out.extend(xml.as_bytes());
    out.extend([0, 1]);
    out.extend(objects(doc, VERSION, None));
    out.extend(pixels(doc));
    out
}

/// `list` is how much room the layer list has and how often it changed; only a test asks for a given one.
pub(crate) fn objects(doc: &Document, version: [i32; 4], list: Option<(i32, i32)>) -> Vec<u8> {
    let layers = doc.layers.len() as i32;
    let (room, changes) = list.unwrap_or(((doc.layers.len().max(4).next_power_of_two()) as i32, layers));
    let notes = notes(doc);
    let (w, h) = (doc.w as i32, doc.h as i32);
    let [a, b, c, d] = version;
    let library = |name: &str| format!("PaintDotNet.{name}, Version={a}.{b}.{c}.{d}, Culture=neutral, PublicKeyToken=null");
    const DATA: i32 = 2;
    let pairs = format!("{PAIR}[]");

    let mut o = Out::default();
    o.u8(0).i32(1).i32(-1).i32(1).i32(0);
    o.library(DATA, &library("Data"));

    let mut ids = Ids(2);
    let (list_id, version_id, notes_id) = (ids.next(), ids.next(), ids.next());
    o.class(5, 1, "PaintDotNet.Document", &["isDisposed", "layers", "width", "height", "savedWith", "userMetadataItems"]);
    o.bytes(&[0, 4, 0, 0, 3, 3]);
    o.u8(1).str("PaintDotNet.LayerList").i32(DATA).u8(8).u8(8).str("System.Version").str(&pairs).i32(DATA);
    o.u8(0).link(list_id).i32(w).i32(h).link(version_id).link(notes_id);

    // Pointing at something that already has a number still uses one up.
    ids.next();
    let items_id = ids.next();
    o.class(5, list_id, "PaintDotNet.LayerList", &["parent", "ArrayList+_items", "ArrayList+_size", "ArrayList+_version"]);
    o.bytes(&[4, 5, 0, 0]).str("PaintDotNet.Document").i32(DATA).u8(8).u8(8).i32(DATA);
    o.link(1).link(items_id).i32(layers).i32(changes);

    o.class(4, version_id, "System.Version", &["_Major", "_Minor", "_Build", "_Revision"]);
    o.bytes(&[0, 0, 0, 0, 8, 8, 8, 8]).i32(a).i32(b).i32(c).i32(d);

    o.u8(7).i32(notes_id).u8(0).i32(1).i32(notes.len() as i32).u8(3).str(PAIR);
    let mut pair = None;
    for (k, v) in &notes {
        let id = -ids.next();
        match pair {
            Some(first) => drop(o.u8(1).i32(id).i32(first)),
            None => {
                pair = Some(id);
                o.class(4, id, PAIR, &["key", "value"]).bytes(&[1, 1]);
            }
        }
        for s in [k, v] {
            o.u8(6).i32(ids.next()).str(s);
        }
    }

    o.u8(16).i32(items_id).i32(room);
    let layer_ids: Vec<i32> = doc.layers.iter().map(|_| ids.next()).collect();
    for id in &layer_ids {
        o.link(*id);
    }
    match room - layers {
        0 => {}
        1 => drop(o.u8(10)),
        n @ 2..=255 => drop(o.u8(13).u8(n as u8)),
        n => drop(o.u8(14).i32(n)),
    }

    let core = ids.next();
    o.library(core, &library("Core"));
    let parts: Vec<[i32; 3]> = doc.layers.iter().map(|_| [ids.next(), ids.next(), ids.next()]).collect();
    for (i, (id, [blend, surface, about])) in layer_ids.iter().zip(&parts).enumerate() {
        if i == 0 {
            o.class(5, *id, "PaintDotNet.BitmapLayer", &["properties", "surface", "Layer+isDisposed", "Layer+width", "Layer+height", "Layer+properties"]);
            o.bytes(&[4, 4, 0, 0, 0, 4]).str("PaintDotNet.BitmapLayer+BitmapLayerProperties").i32(DATA);
            o.str("PaintDotNet.Surface").i32(core).u8(1).u8(8).u8(8).str("PaintDotNet.Layer+LayerProperties").i32(DATA).i32(DATA);
        } else {
            o.u8(1).i32(*id).i32(layer_ids[0]);
        }
        o.link(*blend).link(*surface).u8(0).i32(w).i32(h).link(*about);
    }

    let mut ends = vec![];
    let (mut no_notes, mut mode_id) = (None, None);
    let op = |m: BlendMode| format!("PaintDotNet.UserBlendOps+{m:?}BlendOp");
    // The class says which blend its member is, so every other blend has to say it again.
    let mut like: Vec<(BlendMode, i32)> = vec![];
    for (i, (l, [blend, surface, about])) in doc.layers.iter().zip(&parts).enumerate() {
        let (op_id, block_id, name_id) = (ids.next(), ids.next(), ids.next());
        match like.iter().find(|(m, _)| *m == l.mode) {
            Some((_, first)) => drop(o.u8(1).i32(*blend).i32(*first)),
            None => {
                like.push((l.mode, *blend));
                o.class(5, *blend, "PaintDotNet.BitmapLayer+BitmapLayerProperties", &["blendOp"]);
                o.u8(4).str(&op(l.mode)).i32(DATA).i32(DATA);
            }
        }
        o.link(op_id);
        if i == 0 {
            o.class(5, *surface, "PaintDotNet.Surface", &["width", "height", "stride", "scan0"]);
            o.bytes(&[0, 0, 0, 4, 8, 8, 8]).str("PaintDotNet.MemoryBlock").i32(core).i32(core);
        } else {
            o.u8(1).i32(*surface).i32(parts[0][1]);
        }
        o.i32(w).i32(h).i32(w * 4).link(block_id);
        if i == 0 {
            o.class(5, *about, "PaintDotNet.Layer+LayerProperties", &["name", "userMetadataItems", "visible", "isBackground", "opacity", "blendMode"]);
            o.bytes(&[1, 3, 0, 0, 0, 4]).str(&pairs).u8(1).u8(1).u8(2).str("PaintDotNet.LayerBlendMode").i32(DATA).i32(DATA);
        } else {
            o.u8(1).i32(*about).i32(parts[0][2]);
        }
        let here = ids.next();
        let notes_id = *no_notes.get_or_insert(here);
        o.u8(6).i32(name_id).str(&l.name).link(notes_id).u8(l.visible as u8).u8(l.background as u8).u8(l.opacity);
        let id = -ids.next();
        match mode_id {
            Some(first) => drop(o.u8(1).i32(id).i32(first)),
            None => {
                mode_id = Some(id);
                o.class(5, id, "PaintDotNet.LayerBlendMode", &["value__"]).bytes(&[0, 8]).i32(DATA);
            }
        }
        o.i32(l.mode as i32);
        ends.push((l.mode, op_id, block_id));
    }

    let mut like: Vec<(BlendMode, i32)> = vec![];
    for (i, (mode, op_id, block_id)) in ends.iter().enumerate() {
        match like.iter().find(|(m, _)| m == mode) {
            Some((_, first)) => drop(o.u8(1).i32(*op_id).i32(*first)),
            None => {
                like.push((*mode, *op_id));
                o.class(5, *op_id, &op(*mode), &[]).i32(DATA);
            }
        }
        if i == 0 {
            o.class(5, *block_id, "PaintDotNet.MemoryBlock", &["length64", "hasParent", "deferred"]);
            o.bytes(&[0, 0, 0, 9, 1, 1]).i32(core);
        } else {
            o.u8(1).i32(*block_id).i32(ends[0].2);
        }
        o.bytes(&(doc.w as i64 * 4 * doc.h as i64).to_le_bytes()).u8(0).u8(1);
        if i == 0 {
            o.u8(7).i32(no_notes.expect("there is a layer")).u8(0).i32(1).i32(0).u8(3).str(PAIR);
        }
    }
    o.u8(11);
    o.0
}

/// Each layer's pixels in pieces, each packed by itself so they can be packed side by side.
fn pixels(doc: &Document) -> Vec<u8> {
    let mut out = vec![];
    for l in &doc.layers {
        let bytes: Vec<u8> = l.px.to_pixels().into_iter().flat_map(|[r, g, b, a]| [b, g, r, a]).collect();
        let parts: Vec<Vec<u8>> = bytes
            .par_chunks(PIECE)
            .map(|c| {
                let mut z = GzEncoder::new(vec![], Compression::default());
                z.write_all(c).expect("writing to memory");
                z.finish().expect("writing to memory")
            })
            .collect();
        out.push(0);
        out.extend((PIECE as u32).to_be_bytes());
        for (i, p) in parts.iter().enumerate() {
            out.extend((i as u32).to_be_bytes());
            out.extend((p.len() as u32).to_be_bytes());
            out.extend(p);
        }
    }
    out
}

/// The notes the file came with, with the print size (tags 296, 282, 283) as it is now. Only those in
/// its own form: what a PNG says in words is not for here.
fn notes(doc: &Document) -> Vec<(String, String)> {
    let own = |k: &str| !k.starts_with(crate::files::WORDS);
    let tag = |v: &str| v.split("id=\"").nth(1).and_then(|s| s.split('"').next()).map(str::to_owned);
    let size = |v: &str| matches!(tag(v).as_deref(), Some("282" | "283" | "296"));
    if super::read::dpi_of(&doc.notes).is_some_and(|d| (d - doc.dpi).abs() < 1e-3) {
        return doc.notes.iter().filter(|(k, _)| own(k)).cloned().collect();
    }
    let mut out: Vec<_> = doc.notes.iter().filter(|(k, v)| own(k) && !size(v)).cloned().collect();
    let dpi = {
        let mut v = ((doc.dpi * 1000.0).round() as u32).to_le_bytes().to_vec();
        v.extend(1000u32.to_le_bytes());
        base64(&v)
    };
    let add = [
        "<exif id=\"296\" len=\"2\" type=\"3\" value=\"AgA=\" />".to_owned(),
        format!("<exif id=\"282\" len=\"8\" type=\"5\" value=\"{dpi}\" />"),
        format!("<exif id=\"283\" len=\"8\" type=\"5\" value=\"{dpi}\" />"),
    ];
    for v in add {
        let key = (0..).map(|n| format!("$exif.tag{n}[0]")).find(|k| out.iter().all(|(o, _)| o != k)).expect("a free number");
        out.push((key, v));
    }
    out
}

struct Ids(i32);

impl Ids {
    fn next(&mut self) -> i32 {
        self.0 += 1;
        self.0
    }
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, v: u8) -> &mut Out {
        self.0.push(v);
        self
    }
    fn bytes(&mut self, v: &[u8]) -> &mut Out {
        self.0.extend(v);
        self
    }
    fn i32(&mut self, v: i32) -> &mut Out {
        self.bytes(&v.to_le_bytes())
    }
    fn str(&mut self, s: &str) -> &mut Out {
        let mut n = s.len();
        while n > 127 {
            self.u8(n as u8 | 128);
            n >>= 7;
        }
        self.u8(n as u8).bytes(s.as_bytes())
    }
    /// A pointer to another object.
    fn link(&mut self, id: i32) -> &mut Out {
        self.u8(9).i32(id)
    }
    fn library(&mut self, id: i32, name: &str) -> &mut Out {
        self.u8(12).i32(id).str(name)
    }
    fn class(&mut self, record: u8, id: i32, name: &str, members: &[&str]) -> &mut Out {
        self.u8(record).i32(id).str(name).i32(members.len() as i32);
        for m in members {
            self.str(m);
        }
        self
    }
}

pub(crate) fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { ABC[(v >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}
