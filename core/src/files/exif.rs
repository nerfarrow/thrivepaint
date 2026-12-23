//! What a file says about its picture: the camera's notes (EXIF), what programs added (XMP), and
//! what its colors are (ICC). A document keeps all of it as a `.pdn` file does, a list of entries
//! with a number each, so that it is the same from whatever file it came; XMP and the profile are
//! entries of their own there (700 and 34675), as in a TIFF file.

use crate::pdn::{base64, unbase64};
use std::collections::BTreeMap;

pub type Notes = Vec<(String, String)>;

/// The three, as most files have them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    pub icc: Vec<u8>,
    pub exif: Vec<u8>,
    pub xmp: Vec<u8>,
}

/// One entry. `kind` is EXIF's number for how it is written; the numbers in it have their small end first.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub id: u16,
    pub kind: u16,
    pub data: Vec<u8>,
}

pub const XMP: u16 = 700;
pub const ICC: u16 = 34675;
const EXIF_LIST: u16 = 34665;
const GPS_LIST: u16 = 34853;
const TURN: u16 = 274;
const ACROSS: u16 = 282;
const DOWN: u16 = 283;
const UNIT: u16 = 296;

/// How many bytes one value has, and of how many numbers it is made: what has to be turned round
/// when a file has the big end first.
fn size(kind: u16) -> Option<(usize, usize)> {
    Some(match kind {
        1 | 2 | 6 | 7 => (1, 1),
        3 | 8 => (2, 2),
        4 | 9 | 11 | 13 => (4, 4),
        5 | 10 => (8, 4),
        12 => (8, 8),
        _ => return None,
    })
}

/// Where an entry belongs. There are three lists, and their numbers don't meet.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum List {
    Picture,
    Camera,
    Place,
}

fn list(id: u16) -> List {
    match id {
        0..=31 => List::Place,
        33434 | 33437 | 34850..=34852 | 34854..=34869 => List::Camera,
        40091..=40095 => List::Picture,
        36864..=42240 => List::Camera,
        _ => List::Picture,
    }
}

/// What only says how the file itself is laid out, or stopped being true.
fn stays(id: u16) -> bool {
    !matches!(id, 254..=268 | 273 | TURN | 277..=281 | 284..=292 | 297 | 301 | 317..=347 | 512..=532 | 34377 | EXIF_LIST | GPS_LIST | 37724 | 40965 | 50341 | 20480..=20999)
}

/// A list of entries in EXIF's own form, which is that of a TIFF file. Damaged ones are left out.
pub fn read(d: &[u8]) -> Vec<Tag> {
    let big = match d.get(..4) {
        Some(b"II*\0") => false,
        Some(b"MM\0*") => true,
        _ => return vec![],
    };
    let n16 = |at: usize| d.get(at..at + 2).map(|b| if big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) });
    let n32 = |at: usize| d.get(at..at + 4).map(|b| b.try_into().expect("four")).map(|b| if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) });
    let mut out: Vec<Tag> = vec![];
    let mut lists = vec![(n32(4), List::Picture)];
    let mut seen = vec![];
    while let Some((at, of)) = lists.pop() {
        let Some(at) = at.map(|a| a as usize).filter(|a| !seen.contains(a)) else { continue };
        seen.push(at);
        for i in 0..n16(at).unwrap_or(0) as usize {
            let e = at + 2 + 12 * i;
            let (Some(id), Some(kind), Some(n)) = (n16(e), n16(e + 2), n32(e + 4)) else { break };
            match id {
                EXIF_LIST | GPS_LIST => {
                    if of == List::Picture {
                        lists.push((n32(e + 8), if id == GPS_LIST { List::Place } else { List::Camera }));
                    }
                    continue;
                }
                _ => {}
            }
            let Some((one, number)) = size(kind) else { continue };
            let Some(len) = one.checked_mul(n as usize).filter(|l| *l > 0) else { continue };
            let from = if len <= 4 { e + 8 } else { n32(e + 8).unwrap_or(0) as usize };
            let Some(v) = from.checked_add(len).and_then(|to| d.get(from..to)) else { continue };
            // The numbers of one list mean something else in another.
            if (list(id) != of && id != TURN) || out.iter().any(|t| t.id == id) {
                continue;
            }
            let data = if big { v.chunks(number).flat_map(|c| c.iter().rev().copied()).collect() } else { v.to_vec() };
            out.push(Tag { id, kind, data });
        }
    }
    out
}

/// How the picture has to be turned to stand upright, 1 to 8; 1 is upright already.
pub fn turn(tags: &[Tag]) -> u8 {
    tags.iter().find(|t| t.id == TURN).and_then(|t| t.data.first()).copied().filter(|n| (1..=8).contains(n)).unwrap_or(1)
}

/// What is worth keeping of a file's notes.
pub fn notes(p: Parts) -> Notes {
    let mut tags = read(&p.exif);
    for (id, kind, data) in [(XMP, 1, p.xmp), (ICC, 7, p.icc)] {
        if !data.is_empty() {
            tags.retain(|t| t.id != id);
            tags.push(Tag { id, kind, data });
        }
    }
    tags.retain(|t| stays(t.id) && !t.data.is_empty());
    tags.retain_mut(|t| match t.id {
        XMP => still_true(&mut t.data),
        // What the pixels are now is red, green and blue: a profile for grays or inks says nothing about them.
        ICC => t.data.get(16..20) == Some(b"RGB ") && t.data.get(36..40) == Some(b"acsp"),
        _ => true,
    });
    tags.sort_by_key(|t| t.id);
    tags.iter().enumerate().map(|(i, t)| note(i, t)).collect()
}

/// XMP can say how the picture is turned, as the camera's notes do, and that is done by now. And it
/// can speak of other pictures or a film behind the first one, which are gone once it is saved.
fn still_true(x: &mut Vec<u8>) -> bool {
    let Ok(s) = std::str::from_utf8(x) else { return false };
    if ["Container:Directory", "GContainer", "hdrgm:", "MotionPhoto", "MicroVideo"].iter().any(|w| s.contains(w)) {
        return false;
    }
    let mut s = s.to_owned();
    for (from, to) in [("tiff:Orientation=\"", '"'), ("tiff:Orientation='", '\''), ("<tiff:Orientation>", '<')] {
        if let Some(at) = s.find(from).map(|i| i + from.len()) {
            if let Some(n) = s[at..].find(to) {
                s.replace_range(at..at + n, "1");
            }
        }
    }
    *x = s.into_bytes();
    true
}

/// As a `.pdn` file has it.
pub fn note(i: usize, t: &Tag) -> (String, String) {
    (format!("$exif.tag{i}[0]"), format!("<exif id=\"{}\" len=\"{}\" type=\"{}\" value=\"{}\" />", t.id, t.data.len(), t.kind, base64(&t.data)))
}

pub fn tag(key: &str, value: &str) -> Option<Tag> {
    let of = |name: &str| value.split_once(&format!("{name}=\"")).and_then(|v| v.1.split('"').next());
    key.starts_with("$exif.").then_some(())?;
    Some(Tag { id: of(" id")?.parse().ok()?, kind: of(" type")?.parse().ok()?, data: unbase64(of(" value")?)? })
}

/// The entries again, with the print size and the number of pixels as they are now. Nothing but those
/// means that there is nothing to say.
pub fn tags(notes: &[(String, String)], dpi: f64, (w, h): (u32, u32)) -> Vec<Tag> {
    let mut all: BTreeMap<u16, Tag> = notes.iter().filter_map(|(k, v)| tag(k, v)).filter(|t| stays(t.id) && size(t.kind).is_some_and(|s| !t.data.is_empty() && t.data.len() % s.0 == 0)).map(|t| (t.id, t)).collect();
    let long = |id: u16, v: &[u32]| Tag { id, kind: if v.len() > 1 { 5 } else { 4 }, data: v.iter().flat_map(|n| n.to_le_bytes()).collect() };
    for (id, n) in [(40962, w), (40963, h)] {
        all.entry(id).and_modify(|t| *t = long(id, &[n]));
    }
    let fine = [(dpi * 1000.0).round().clamp(1.0, 4e9) as u32, 1000];
    all.insert(ACROSS, long(ACROSS, &fine));
    all.insert(DOWN, long(DOWN, &fine));
    all.insert(UNIT, Tag { id: UNIT, kind: 3, data: vec![2, 0] });
    all.into_values().collect()
}

/// Only the print size, which other places in a file say as well.
pub fn bare(tags: &[Tag]) -> bool {
    tags.iter().all(|t| matches!(t.id, ACROSS | DOWN | UNIT | XMP | ICC))
}

/// Dots per inch, if the notes say so.
pub fn dpi(tags: &[Tag]) -> Option<f64> {
    let get = |id| tags.iter().find(|t| t.id == id);
    let t = get(ACROSS).filter(|t| t.kind == 5 && t.data.len() >= 8)?;
    let n = |at: usize| u32::from_le_bytes(t.data[at..at + 4].try_into().expect("four")) as f64;
    let k = match get(UNIT).and_then(|t| t.data.first()) {
        Some(3) => 2.54,
        // Only how wide a pixel is for its height.
        Some(1) => return None,
        _ => 1.0,
    };
    let dpi = (n(0) / n(4) * k * 1000.0).round() / 1000.0;
    (1.0..=100_000.0).contains(&dpi).then_some(dpi)
}

/// In EXIF's own form.
pub fn write(tags: &[Tag]) -> Vec<u8> {
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    lists(tags, vec![], &mut out);
    out
}

/// One list after the other, from the end of `out` on, the picture's first and with `more` in it.
pub fn lists(tags: &[Tag], more: Vec<Tag>, out: &mut Vec<u8>) {
    let of = |l: List| tags.iter().filter(|t| list(t.id) == l && !matches!(t.id, XMP | ICC)).cloned().collect::<Vec<_>>();
    let (camera, place) = (of(List::Camera), of(List::Place));
    let mut first = of(List::Picture);
    first.extend(more);
    let at = |id| Tag { id, kind: 4, data: vec![0; 4] };
    first.extend((!camera.is_empty()).then(|| at(EXIF_LIST)));
    first.extend((!place.is_empty()).then(|| at(GPS_LIST)));
    let mut holes = one(first, out);
    for (id, l) in [(EXIF_LIST, camera), (GPS_LIST, place)] {
        if let Some(hole) = holes.remove(&id).filter(|_| !l.is_empty()) {
            let here = out.len() as u32;
            out[hole..hole + 4].copy_from_slice(&here.to_le_bytes());
            one(l, out);
        }
    }
}

/// Writes one list and hands out where the value of each entry stands.
fn one(mut l: Vec<Tag>, out: &mut Vec<u8>) -> BTreeMap<u16, usize> {
    l.sort_by_key(|t| t.id);
    let mut places = BTreeMap::new();
    let mut after = out.len() + 2 + 12 * l.len() + 4;
    let mut rest: Vec<u8> = vec![];
    out.extend((l.len() as u16).to_le_bytes());
    for t in &l {
        let one = size(t.kind).map_or(1, |s| s.0);
        out.extend(t.id.to_le_bytes());
        out.extend(t.kind.to_le_bytes());
        out.extend(((t.data.len() / one) as u32).to_le_bytes());
        if t.data.len() <= 4 {
            places.insert(t.id, out.len());
            let mut v = t.data.clone();
            v.resize(4, 0);
            out.extend(v);
        } else {
            places.insert(t.id, after);
            out.extend((after as u32).to_le_bytes());
            rest.extend(&t.data);
            after += t.data.len();
            // Every one begins at an even place.
            if t.data.len() % 2 == 1 {
                rest.push(0);
                after += 1;
            }
        }
    }
    out.extend([0; 4]);
    out.extend(rest);
    places
}

/// For a JPEG XR file, which keeps them in lists of its own: the camera's entries and the place's,
/// each a list alone with its numbers counted from its own start, and the picture's entries.
pub fn apart(tags: &[Tag]) -> (Vec<u8>, Vec<u8>, Vec<Tag>) {
    let of = |l: List| tags.iter().filter(|t| list(t.id) == l && !matches!(t.id, XMP | ICC)).cloned().collect::<Vec<_>>();
    let alone = |l: Vec<Tag>| {
        let mut out = vec![];
        if !l.is_empty() {
            one(l, &mut out);
        }
        out
    };
    (alone(of(List::Camera)), alone(of(List::Place)), of(List::Picture))
}

/// The three again, for the files that have them apart.
pub fn parts(tags: &[Tag]) -> Parts {
    let of = |id| tags.iter().find(|t| t.id == id).map(|t| t.data.clone()).unwrap_or_default();
    Parts { icc: of(ICC), xmp: of(XMP), exif: if bare(tags) { vec![] } else { write(tags) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Tag> {
        vec![
            Tag { id: 1, kind: 2, data: b"N\0".to_vec() },
            Tag { id: 2, kind: 5, data: (1u32..=6).flat_map(|n| n.to_le_bytes()).collect() },
            Tag { id: 271, kind: 2, data: b"Motorola\0".to_vec() },
            Tag { id: 33434, kind: 5, data: [1u32, 250].iter().flat_map(|n| n.to_le_bytes()).collect() },
            Tag { id: 36867, kind: 2, data: b"2026:12:19 14:00:00\0".to_vec() },
            Tag { id: 40962, kind: 4, data: 4000u32.to_le_bytes().to_vec() },
        ]
    }

    /// The same with the big end first, as many cameras write it.
    fn big(d: &[u8]) -> Vec<u8> {
        let le = |at: usize| u16::from_le_bytes([d[at], d[at + 1]]);
        let le4 = |at: usize| u32::from_le_bytes(d[at..at + 4].try_into().unwrap());
        let mut o = d.to_vec();
        o[..4].copy_from_slice(b"MM\0*");
        o[4..8].copy_from_slice(&8u32.to_be_bytes());
        let mut lists = vec![8usize];
        while let Some(at) = lists.pop() {
            let n = le(at);
            o[at..at + 2].copy_from_slice(&n.to_be_bytes());
            for i in 0..n as usize {
                let e = at + 2 + 12 * i;
                let (id, kind, many) = (le(e), le(e + 2), le4(e + 4));
                if [EXIF_LIST, GPS_LIST].contains(&id) {
                    lists.push(le4(e + 8) as usize);
                }
                let (one, number) = size(kind).unwrap();
                let len = one * many as usize;
                let from = if len <= 4 { e + 8 } else { le4(e + 8) as usize };
                o[from..from + len].copy_from_slice(&d[from..from + len].chunks(number).flat_map(|c| c.iter().rev().copied()).collect::<Vec<_>>());
                if len > 4 {
                    o[e + 8..e + 12].copy_from_slice(&le4(e + 8).to_be_bytes());
                }
                o[e..e + 2].copy_from_slice(&id.to_be_bytes());
                o[e + 2..e + 4].copy_from_slice(&kind.to_be_bytes());
                o[e + 4..e + 8].copy_from_slice(&many.to_be_bytes());
            }
        }
        o
    }

    #[test]
    fn there_and_back() {
        let d = write(&some());
        let sorted = |mut v: Vec<Tag>| {
            v.sort_by_key(|t| t.id);
            v
        };
        assert_eq!(sorted(read(&d)), some());
        assert_eq!(sorted(read(&big(&d))), some());
        let notes = notes(Parts { exif: d, ..Parts::default() });
        assert_eq!(notes.len(), 6);
        assert!(notes[2].1.starts_with("<exif id=\"271\" len=\"9\" type=\"2\" value=\""), "{}", notes[2].1);
        let new = tags(&notes, 300.0, (123, 45));
        assert_eq!((dpi(&new), new.iter().find(|t| t.id == 40962).unwrap().data[0]), (Some(300.0), 123));
        // A picture that says nothing gets nothing but its print size, which the file has elsewhere.
        assert!(bare(&tags(&[], 96.0, (5, 5))) && parts(&tags(&[], 96.0, (5, 5))) == Parts::default());
    }

    #[test]
    fn what_stopped_being_true() {
        let mut t = some();
        t.push(Tag { id: TURN, kind: 3, data: vec![6, 0] });
        let d = write(&t);
        assert_eq!(turn(&read(&d)), 6);
        let xmp = b"<x tiff:Orientation=\"6\" xmp:Rating=\"5\"/>".to_vec();
        let n = notes(Parts { exif: d.clone(), xmp, icc: vec![7; 200] });
        let t = tags(&n, 96.0, (1, 1));
        assert!(turn(&t) == 1 && !t.iter().any(|t| [TURN, ICC].contains(&t.id)));
        assert_eq!(t.iter().find(|t| t.id == XMP).unwrap().data, b"<x tiff:Orientation=\"1\" xmp:Rating=\"5\"/>");
        let n = notes(Parts { exif: d, xmp: b"<x GCamera:MotionPhoto=\"1\"/>".to_vec(), icc: vec![] });
        assert!(!tags(&n, 96.0, (1, 1)).iter().any(|t| t.id == XMP));
    }

    #[test]
    fn damaged_ones() {
        let good = write(&some());
        for cut in 0..good.len() {
            let _ = read(&good[..cut]);
        }
        for at in 0..good.len() {
            for with in [0x01, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[at] ^= with;
                let _ = (read(&bad), write(&read(&bad)));
            }
        }
    }
}
