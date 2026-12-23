use super::nrbf::{Graph, Object, Reader, Result, Value};
use crate::blend::BlendMode;
use crate::document::{Document, Layer};
use crate::files::memory;
use crate::raster::Raster;
use crate::Px;
use flate2::read::GzDecoder;
use rayon::prelude::*;
use std::io::Read;
use std::sync::Arc;

/// Bigger than this each way is refused, as a damaged file would be.
const LARGEST: i64 = 262_144;

pub fn read(data: &[u8]) -> Result<Document> {
    let mut at = 0;
    // The very first versions had no header at all.
    if data.starts_with(b"PDN3") {
        let n = data.get(4..7).ok_or("the file ends too early")?;
        at = 7 + u32::from_le_bytes([n[0], n[1], n[2], 0]) as usize;
    }
    let body = data.get(at..).ok_or("the file ends too early")?;
    let unpacked;
    let (stream, start) = match body {
        [0, 1, ..] => (body, 2),
        [0x1f, 0x8b, ..] => {
            let mut v = vec![];
            GzDecoder::new(body).take(memory() / 2).read_to_end(&mut v).map_err(|e| format!("can't be unpacked: {e}"))?;
            unpacked = v;
            (&unpacked[..], 0)
        }
        _ => return Err("this isn't a .pdn file".into()),
    };
    let mut r = Reader::new(stream, start);
    let g = r.read()?;
    let mut loose = Pieces { data: stream, at: r.at };
    document(&g, &mut loose)
}

fn document(g: &Graph, loose: &mut Pieces) -> Result<Document> {
    let root = Value::Ref(g.root);
    let (class, _) = g.class(&root)?;
    if class != "PaintDotNet.Document" {
        return Err(format!("holds a {class}, not a picture"));
    }
    let (w, h) = (g.int(&root, "width")?, g.int(&root, "height")?);
    if !(1..=LARGEST).contains(&w) || !(1..=LARGEST).contains(&h) {
        return Err(format!("impossible size {w} x {h}"));
    }
    let (w, h) = (w as u32, h as u32);
    let list = g.member(&root, "layers")?;
    let n = g.int(list, "_size")? as usize;
    let items = g.array(g.member(list, "_items")?)?;
    if n == 0 || n > items.len() {
        return Err("has no layers".into());
    }
    // Each layer once as a picture, and as many as there are processors being unpacked: twice more.
    let each = w as u64 * h as u64 * 4;
    if each.saturating_mul(n as u64 + 2 * n.min(rayon::current_num_threads()) as u64) > memory() {
        return Err(format!("it says it is {w} by {h} pixels with {n} layers, and there isn't enough memory for that"));
    }

    // First where each layer's pixels are, one after the other; then unpack them all at once.
    let mut found = vec![];
    for l in &items[..n] {
        let surface = g.member(l, "surface")?;
        let (lw, lh, stride) = (g.int(surface, "width")?, g.int(surface, "height")?, g.int(surface, "stride")?);
        if (lw, lh) != (w as i64, h as i64) || stride < lw * 4 {
            return Err(format!("a layer of {lw} x {lh} in a picture of {w} x {h}"));
        }
        let block = g.member(surface, "scan0")?;
        let size = g.int(block, "length64").or_else(|_| g.int(block, "length"))? as usize;
        let needs = stride as usize * lh as usize;
        if size < needs {
            return Err("a layer with too few pixels".into());
        }
        if stride > lw * 4 + 4096 || size > needs + (1 << 20) {
            return Err("a layer with impossibly many pixels".into());
        }
        let src = if g.bool(block, "deferred").unwrap_or(false) {
            Source::Loose(loose.next(size)?)
        } else {
            Source::Inside(inside(g, block, size, 0)?)
        };
        found.push((l, src, size, stride as usize));
    }
    let pixels: Vec<Result<Raster>> = found
        .par_iter()
        .map(|(_, src, size, stride)| {
            let bytes = src.unpack(*size)?;
            let mut px: Vec<Px> = Vec::with_capacity(w as usize * h as usize);
            for row in bytes.chunks(*stride).take(h as usize) {
                px.extend(row.chunks_exact(4).take(w as usize).map(|p| [p[2], p[1], p[0], p[3]]));
            }
            Ok(Raster::from_pixels(w, h, &px))
        })
        .collect();

    let mut layers = vec![];
    for ((l, ..), px) in found.iter().zip(pixels) {
        let (general, blending) = both_properties(g, l)?;
        let mut layer = Layer::new(g.string(g.member(general, "name")?)?.to_string(), px?);
        layer.visible = g.bool(general, "visible")?;
        layer.background = g.bool(general, "isBackground").unwrap_or(false);
        layer.opacity = g.int(general, "opacity").unwrap_or(255).clamp(0, 255) as u8;
        layer.mode = mode(g, general, blending)?;
        layers.push(layer);
    }
    let mut doc = Document::of(w, h, layers);
    doc.active = 0;
    doc.notes = Arc::new(notes(g, &root));
    doc.dpi = dpi_of(&doc.notes).unwrap_or(96.0);
    Ok(doc)
}

/// The base class has one `properties` (name and such), the bitmap layer another (how it blends).
fn both_properties<'a>(g: &'a Graph, layer: &Value) -> Result<(&'a Value, &'a Value)> {
    let (_, members) = g.class(layer)?;
    let mut base = None;
    let mut own = None;
    for (name, v) in members {
        match &**name {
            "Layer+properties" => base = Some(v),
            "properties" => own = Some(v),
            _ => {}
        }
    }
    let base = base.ok_or("a layer without properties")?;
    Ok((base, own.unwrap_or(base)))
}

/// Version 4 and later number the mode; before that it was the name of a class.
fn mode(g: &Graph, general: &Value, blending: &Value) -> Result<BlendMode> {
    if let Ok(v) = g.member(general, "blendMode") {
        let n = match v {
            Value::Int(n) => *n,
            v => g.int(v, "value__")?,
        };
        if let Some(m) = BlendMode::ALL.get(n as usize) {
            return Ok(*m);
        }
    }
    let Ok(op) = g.member(blending, "blendOp") else { return Ok(BlendMode::Normal) };
    let (class, _) = g.class(op)?;
    let name = class.rsplit('+').next().unwrap_or(class).trim_end_matches("BlendOp");
    Ok(BlendMode::ALL.into_iter().find(|m| format!("{m:?}") == name).unwrap_or_default())
}

fn notes(g: &Graph, root: &Value) -> Vec<(String, String)> {
    let read = || -> Result<Vec<(String, String)>> {
        let mut out = vec![];
        for item in g.array(g.member(root, "userMetadataItems")?)? {
            let (k, v) = (g.member(item, "key")?, g.member(item, "value")?);
            out.push((g.string(k)?.to_string(), g.string(v)?.to_string()));
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

/// The print size is kept the way a camera would: tag 282 a fraction in 8 bytes, 296 whether
/// that is to the inch (2) or the centimetre (3).
pub(super) fn dpi_of(notes: &[(String, String)]) -> Option<f64> {
    let tag = |id: u32| {
        let id = format!("id=\"{id}\"");
        let (_, v) = notes.iter().find(|(k, v)| k.starts_with("$exif.") && v.contains(&id))?;
        unbase64(v.split("value=\"").nth(1)?.split('"').next()?)
    };
    let size = tag(282)?;
    let n = |at: usize| Some(u32::from_le_bytes(size.get(at..at + 4)?.try_into().ok()?) as f64);
    let k = if tag(296).is_some_and(|u| u.first() == Some(&3)) { 2.54 } else { 1.0 };
    let dpi = n(0)? / n(4)? * k;
    (1.0..=100_000.0).contains(&dpi).then_some(dpi)
}

pub(crate) fn unbase64(s: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    let (mut bits, mut n) = (0u32, 0);
    for c in s.bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

enum Source<'a> {
    /// Pieces that came after the objects: whether packed, how big each is, and (number, bytes).
    Loose((bool, usize, Vec<(usize, &'a [u8])>)),
    Inside(Vec<u8>),
}

impl Source<'_> {
    fn unpack(&self, size: usize) -> Result<Vec<u8>> {
        let (packed, piece, parts) = match self {
            Source::Inside(v) => return Ok(v.clone()),
            Source::Loose(l) => l,
        };
        let mut out = vec![0u8; size];
        for (i, data) in parts {
            let to = out.chunks_mut(*piece).nth(*i).ok_or("a piece of pixels too many")?;
            if *packed {
                GzDecoder::new(*data).read_exact(to).map_err(|e| format!("pixels can't be unpacked: {e}"))?;
            } else {
                to.copy_from_slice(data.get(..to.len()).ok_or("a piece of pixels is too short")?);
            }
        }
        Ok(out)
    }
}

/// The pixels behind the objects: for each layer whether they're packed, the size of a piece,
/// and the pieces with their numbers, in whatever order they were finished.
struct Pieces<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Pieces<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.at.checked_add(n).and_then(|end| self.data.get(self.at..end)).ok_or("the pixels end too early")?;
        self.at += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<usize> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().expect("four bytes")) as usize)
    }
    fn next(&mut self, size: usize) -> Result<(bool, usize, Vec<(usize, &'a [u8])>)> {
        let packed = match self.take(1)?[0] {
            0 => true,
            1 => false,
            v => return Err(format!("pixels packed in an unknown way ({v})")),
        };
        let piece = self.u32()?;
        if piece == 0 {
            return Err("impossible piece size".into());
        }
        let n = size.div_ceil(piece);
        let mut seen = vec![false; n];
        let mut parts = vec![];
        for _ in 0..n {
            let (i, len) = (self.u32()?, self.u32()?);
            if i >= n || std::mem::replace(&mut seen[i], true) {
                return Err("a piece of pixels with a wrong number".into());
            }
            parts.push((i, self.take(len)?));
        }
        Ok((packed, piece, parts))
    }
}

/// The oldest form: the pixels are ordinary objects, in one list or in several.
fn inside(g: &Graph, block: &Value, size: usize, deep: u32) -> Result<Vec<u8>> {
    if g.bool(block, "hasParent").unwrap_or(false) {
        if deep > 8 {
            return Err("pixels that are part of one another without end".into());
        }
        let parent = g.member(block, "parentBlock")?;
        let from = g.int(block, "parentOffset64").or_else(|_| g.int(block, "parentOffset"))? as usize;
        let all = inside(g, parent, from.checked_add(size).ok_or("a layer with impossibly many pixels")?, deep + 1)?;
        return Ok(all[from..from + size].to_vec());
    }
    let mut out = vec![];
    let add = |out: &mut Vec<u8>, v: &Value| -> Result<()> {
        match g.object(v)? {
            Object::Bytes(b) => out.extend_from_slice(b),
            _ => return Err("pixels that aren't bytes".into()),
        }
        Ok(())
    };
    if let Ok(v) = g.member(block, "pointerData") {
        add(&mut out, v)?;
    } else {
        let n = g.int(block, "chunkCount").or_else(|_| g.int(block, "bufferCount"))?;
        for i in 0..n {
            let v = g.member(block, &format!("chunk{i}")).or_else(|_| g.member(block, &format!("buffer{i}")))?;
            add(&mut out, v)?;
            if out.len() >= size {
                break;
            }
        }
    }
    if out.len() < size {
        return Err("a layer with too few pixels".into());
    }
    Ok(out)
}
