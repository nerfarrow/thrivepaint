//! The files that are written here and not by a library: PNG, BMP, GIF, TIFF and TGA.

use super::{exif, exif::Tag, Depth, Options, WORDS};
use crate::{adjust::Subject, document::{Document, Layer}, effect::Stop, raster::Raster, Px};
use flate2::{Compress, Compression, FlushCompress};
use rayon::prelude::*;
use std::{borrow::Cow, collections::HashMap};

/// A picture with its colors in a list, 256 at most, and for every pixel which of them it has.
pub struct Listed {
    pub colors: Vec<Px>,
    pub index: Vec<u8>,
}

/// With the colors it has, if they are few enough and each covers all or nothing (or `soft`).
pub fn listed(px: &[Px], w: u32, most: usize, soft: bool) -> Option<Listed> {
    // What can't be seen is all one color.
    let of = |p: &Px| if p[3] == 0 { [0; 4] } else { *p };
    let rows = px.par_chunks(w as usize * 16);
    let all = rows
        .clone()
        .map(|part| {
            let (mut v, mut last) = (vec![], None);
            for c in part.iter().map(of) {
                if last == Some(c) {
                    continue;
                }
                last = Some(c);
                if !v.contains(&c) {
                    if v.len() == most || !(soft || [0, 255].contains(&c[3])) {
                        return None;
                    }
                    v.push(c);
                }
            }
            Some(v)
        })
        .try_reduce(Vec::new, |mut a, b| {
            b.into_iter().for_each(|c| if !a.contains(&c) { a.push(c) });
            (a.len() <= most).then_some(a)
        });
    let mut colors = all?;
    // Those that cover least come first: a PNG names how much they cover only up to the last that isn't solid.
    colors.sort_by_key(|c| (c[3], *c));
    let at: HashMap<Px, u8> = colors.iter().enumerate().map(|(i, c)| (*c, i as u8)).collect();
    let mut index = vec![0; px.len()];
    index.par_chunks_mut(w as usize * 16).zip(rows).for_each(|(to, from)| {
        let mut last = ([0; 4], at.get(&[0; 4]).copied().unwrap_or(0));
        for (to, c) in to.iter_mut().zip(from.iter().map(of)) {
            if last.0 != c {
                last = (c, at[&c]);
            }
            *to = last.1;
        }
    });
    Some(Listed { colors, index })
}

/// With at most that many, one of them for what is see-through if anything is.
pub fn reduced(px: &[Px], w: u32, h: u32, most: usize, o: &Options, stop: &Stop) -> Listed {
    // Covers it less than that, it is gone; else it is all there.
    let hard: Vec<Px> = px.par_iter().map(|p| if p[3] < o.threshold || p[3] == 0 { [0; 4] } else { [p[0], p[1], p[2], 255] }).collect();
    if let Some(l) = listed(&hard, w, most, false) {
        return l;
    }
    let all = Subject::of(&Document::of(w, h, vec![Layer::new("", Raster::from_pixels(w, h, &hard))]));
    let (colors, index) = all.listed(stop, o.reduce, most as u32, o.dither, o.threshold);
    Listed { colors, index }
}

impl Listed {
    /// How many bits it takes to say which.
    fn bits(&self) -> u32 {
        match self.colors.len() {
            0..=2 => 1,
            3..=16 => 4,
            _ => 8,
        }
    }

    /// One row, with several pixels in a byte if they take less than 8 bits. The first one is at the top.
    fn row(&self, w: usize, y: usize, bits: u32) -> Vec<u8> {
        pack(&self.index[y * w..][..w], bits)
    }
}

fn pack(row: &[u8], bits: u32) -> Vec<u8> {
    if bits == 8 {
        return row.to_vec();
    }
    let n = 8 / bits;
    row.chunks(n as usize).map(|c| c.iter().enumerate().fold(0, |b, (i, v)| b | v << (8 - bits * (i as u32 + 1)))).collect()
}

/// What a file holds for its pixels.
enum Body<'a> {
    Listed(Listed, u32),
    /// Red, green and blue.
    Three(&'a [Px]),
    Four(&'a [Px]),
}

/// `soft`: its list of colors can have some that are see-through.
fn body<'a>(px: &'a [Px], w: u32, h: u32, o: &Options, soft: bool, stop: &Stop) -> Body<'a> {
    let few = |bits: u32| {
        let l = reduced(px, w, h, 1 << bits, o, stop);
        Body::Listed(l, bits)
    };
    match o.depth {
        // The fewest that lose nothing.
        Depth::Auto => match listed(px, w, 256, true).filter(|l| soft || l.colors.iter().all(|c| c[3] == 255)) {
            Some(l) => {
                let bits = l.bits();
                Body::Listed(l, bits)
            }
            None if px.par_iter().all(|p| p[3] == 255) => Body::Three(px),
            None => Body::Four(px),
        },
        Depth::B32 => Body::Four(px),
        Depth::B24 => Body::Three(px),
        Depth::B8 => few(8),
        Depth::B4 => few(4),
        Depth::B1 => few(1),
    }
}

// ---- packing ----

/// Packs it as zlib does, in pieces that are worked on side by side.
fn zlib(data: &[u8]) -> Vec<u8> {
    const PIECE: usize = 1 << 20;
    let last = data.len().div_ceil(PIECE).max(1) - 1;
    let parts: Vec<Vec<u8>> = (0..=last)
        .into_par_iter()
        .map(|i| {
            let from = &data[i * PIECE..data.len().min((i + 1) * PIECE)];
            let mut c = Compress::new(Compression::new(6), false);
            let mut out = Vec::with_capacity(from.len() / 2 + 64);
            let how = if i == last { FlushCompress::Finish } else { FlushCompress::Sync };
            loop {
                let (done, room) = (c.total_in() as usize, out.capacity() - out.len());
                let end = c.compress_vec(&from[done..], &mut out, how).expect("it can always be packed");
                // Room left over means that all of it is out.
                if end == flate2::Status::StreamEnd || (i < last && c.total_in() as usize == from.len() && out.len() < out.capacity() && room > 0) {
                    return out;
                }
                out.reserve(from.len() / 4 + 64);
            }
        })
        .collect();
    let mut out = vec![0x78, 0x9c];
    parts.iter().for_each(|p| out.extend(p));
    let mut sum = simd_adler32::Adler32::new();
    sum.write(data);
    out.extend(sum.finish().to_be_bytes());
    out
}

/// PNG's five ways to say a row by what is round it; the one with the smallest numbers is taken.
/// `step` is how many bytes a pixel has.
fn filtered(row: &[u8], above: &[u8], step: usize, out: &mut Vec<u8>) {
    let n = row.len();
    let left = |i: usize| if i < step { 0 } else { row[i - step] };
    let corner = |i: usize| if i < step { 0 } else { above[i - step] };
    let paeth = |i: usize| {
        let (a, b, c) = (left(i) as i32, above[i] as i32, corner(i) as i32);
        let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
        if pa <= pb && pa <= pc { a as u8 } else if pb <= pc { b as u8 } else { c as u8 }
    };
    let guess: [&dyn Fn(usize) -> u8; 5] = [&|_| 0, &left, &|i| above[i], &|i| ((left(i) as u16 + above[i] as u16) / 2) as u8, &paeth];
    let mut best: Option<(u64, u8, Vec<u8>)> = None;
    let mut v = vec![0u8; n];
    for (k, g) in guess.iter().enumerate() {
        v.iter_mut().enumerate().for_each(|(i, v)| *v = row[i].wrapping_sub(g(i)));
        let cost = v.iter().map(|v| (*v as i8).unsigned_abs() as u64).sum();
        if best.as_ref().is_none_or(|b| cost < b.0) {
            best = Some((cost, k as u8, v.clone()));
        }
    }
    let (_, k, v) = best.expect("one of five");
    out.push(k);
    out.extend(v);
}

// ---- PNG ----

pub fn png(w: u32, h: u32, px: &[Px], o: &Options, dpi: Option<f64>, notes: &[Tag], words: &[(String, String)], stop: &Stop) -> Result<Vec<u8>, String> {
    use png::{BitDepth, ColorType, Info, PixelDimensions, Unit};
    let body = body(px, w, h, o, true, stop);
    let parts = exif::parts(notes);
    let mut info = Info::with_size(w, h);
    info.interlaced = o.interlaced;
    info.pixel_dims = dpi.map(|d| (d / 0.0254).round() as u32).map(|n| PixelDimensions { xppu: n, yppu: n, unit: Unit::Meter });
    info.icc_profile = (!parts.icc.is_empty()).then(|| Cow::Owned(parts.icc));
    info.exif_metadata = (!parts.exif.is_empty()).then(|| Cow::Owned(parts.exif));
    (info.color_type, info.bit_depth) = match &body {
        Body::Listed(l, bits) => {
            info.palette = Some(l.colors.iter().flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>().into());
            let soft = l.colors.iter().rposition(|c| c[3] < 255).map_or(0, |i| i + 1);
            info.trns = (soft > 0).then(|| l.colors[..soft].iter().map(|c| c[3]).collect::<Vec<_>>().into());
            (ColorType::Indexed, [BitDepth::One, BitDepth::Four, BitDepth::Eight][bits.trailing_zeros().saturating_sub(1).min(2) as usize])
        }
        Body::Three(_) => (ColorType::Rgb, BitDepth::Eight),
        Body::Four(_) => (ColorType::Rgba, BitDepth::Eight),
    };
    let mut out = vec![];
    let mut e = png::Encoder::with_info(&mut out, info).map_err(|e| e.to_string())?;
    if !parts.xmp.is_empty() {
        if let Ok(x) = String::from_utf8(parts.xmp) {
            e.add_itxt_chunk(XMP_WORD.into(), x).map_err(|e| e.to_string())?;
        }
    }
    for (k, v) in words.iter().filter_map(|(k, v)| Some((k.strip_prefix(WORDS)?, v))) {
        // Its words are Latin letters, or else of any kind.
        let simple = v.chars().all(|c| (c as u32) < 256);
        let _ = if simple { e.add_text_chunk(k.into(), v.clone()) } else { e.add_itxt_chunk(k.into(), v.clone()) };
    }
    let mut to = e.write_header().map_err(|e| e.to_string())?;
    let (wz, hz) = (w as usize, h as usize);
    // The whole picture, or seven that are finer and finer: where each begins, and its steps.
    const PASSES: [(usize, usize, usize, usize); 7] = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
    let passes: &[_] = if o.interlaced { &PASSES } else { &[(0, 0, 1, 1)] };
    let mut data = vec![];
    for &(x0, y0, dx, dy) in passes {
        if x0 >= wz || y0 >= hz {
            continue;
        }
        let xs = || (x0..wz).step_by(dx);
        let row = |y: usize| -> Vec<u8> {
            let at = y * wz;
            match &body {
                Body::Listed(l, 8) if dx == 1 => l.index[at..at + wz].to_vec(),
                Body::Listed(l, bits) => pack(&xs().map(|x| l.index[at + x]).collect::<Vec<_>>(), *bits),
                Body::Three(px) if dx == 1 => px[at..at + wz].iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
                Body::Three(px) => xs().flat_map(|x| px[at + x][..3].to_vec()).collect(),
                Body::Four(px) if dx == 1 => px[at..at + wz].as_flattened().to_vec(),
                Body::Four(px) => xs().flat_map(|x| px[at + x]).collect(),
            }
        };
        let rows: Vec<usize> = (y0..hz).step_by(dy).collect();
        let parts: Vec<Vec<u8>> = rows
            .par_chunks(64)
            .enumerate()
            .map(|(i, ys)| {
                let mut above = if i > 0 { row(ys[0] - dy) } else { vec![0; row(ys[0]).len()] };
                let mut out = Vec::with_capacity((above.len() + 1) * ys.len());
                for y in ys {
                    let now = row(*y);
                    match &body {
                        // Numbers of colors have nothing to do with their neighbors'.
                        Body::Listed(..) => {
                            out.push(0);
                            out.extend(&now);
                        }
                        Body::Three(_) => filtered(&now, &above, 3, &mut out),
                        Body::Four(_) => filtered(&now, &above, 4, &mut out),
                    }
                    above = now;
                }
                out
            })
            .collect();
        parts.iter().for_each(|p| data.extend(p));
    }
    for part in zlib(&data).chunks(1 << 30) {
        to.write_chunk(png::chunk::IDAT, part).map_err(|e| e.to_string())?;
    }
    to.write_chunk(png::chunk::IEND, &[]).map_err(|e| e.to_string())?;
    // It would write an end of its own, and complain that it was given no picture.
    std::mem::forget(to);
    Ok(out)
}

pub const XMP_WORD: &str = "XML:com.adobe.xmp";

// ---- BMP ----

pub fn bmp(w: u32, h: u32, px: &[Px], o: &Options, dpi: f64, stop: &Stop) -> Result<Vec<u8>, String> {
    let body = body(px, w, h, o, false, stop);
    let (bits, colors) = match &body {
        Body::Listed(l, bits) => (*bits, l.colors.len()),
        Body::Three(_) => (24, 0),
        Body::Four(_) => (32, 0),
    };
    let wz = w as usize;
    let line = (wz * bits as usize).div_ceil(32) * 4;
    // With how much each pixel covers it takes a longer header, that says where in the four bytes it is.
    let head = if bits == 32 { 108u32 } else { 40 };
    let start = 14 + head + 4 * colors as u32;
    if start as usize + line * h as usize > u32::MAX as usize {
        return Err("a BMP file can be 4 GB at most".into());
    }
    let mut out = Vec::with_capacity(start as usize + line * h as usize);
    out.extend(b"BM");
    out.extend((start + (line * h as usize) as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(start.to_le_bytes());
    out.extend(head.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((h as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend((bits as u16).to_le_bytes());
    out.extend((if bits == 32 { 3u32 } else { 0 }).to_le_bytes());
    out.extend(((line * h as usize) as u32).to_le_bytes());
    let meter = (dpi / 0.0254).round() as i32;
    [meter, meter, colors as i32, 0].iter().for_each(|v| out.extend(v.to_le_bytes()));
    if bits == 32 {
        [0x00ff_0000u32, 0xff00, 0xff, 0xff00_0000].iter().for_each(|m| out.extend(m.to_le_bytes()));
        out.extend(b"BGRs");
        out.resize(start as usize, 0);
    }
    if let Body::Listed(l, _) = &body {
        l.colors.iter().for_each(|c| out.extend([c[2], c[1], c[0], 0]));
    }
    // The last row first.
    let rows: Vec<Vec<u8>> = (0..h as usize)
        .into_par_iter()
        .rev()
        .map(|y| {
            let mut r = match &body {
                Body::Listed(l, bits) => l.row(wz, y, *bits),
                Body::Three(px) => px[y * wz..][..wz].iter().flat_map(|p| [p[2], p[1], p[0]]).collect(),
                Body::Four(px) => px[y * wz..][..wz].iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
            };
            r.resize(line, 0);
            r
        })
        .collect();
    rows.iter().for_each(|r| out.extend(r));
    Ok(out)
}

// ---- GIF ----

pub fn gif(w: u32, h: u32, px: &[Px], o: &Options, stop: &Stop) -> Result<Vec<u8>, String> {
    let (Ok(w16), Ok(h16)) = (u16::try_from(w), u16::try_from(h)) else { return Err("a GIF can be 65535 pixels wide and high at most".into()) };
    let l = reduced(px, w, h, 256, o, stop);
    let colors: Vec<u8> = l.colors.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
    let mut out = vec![];
    let mut e = gif::Encoder::new(&mut out, w16, h16, &colors).map_err(|e| e.to_string())?;
    let frame = gif::Frame { width: w16, height: h16, buffer: l.index.into(), transparent: l.colors.iter().position(|c| c[3] == 0).map(|i| i as u8), ..gif::Frame::default() };
    e.write_frame(&frame).map_err(|e| e.to_string())?;
    drop(e);
    Ok(out)
}

// ---- TIFF ----

pub fn tiff(w: u32, h: u32, px: &[Px], o: &Options, tags: &[Tag], stop: &Stop) -> Result<Vec<u8>, String> {
    let body = body(px, w, h, o, false, stop);
    let wz = w as usize;
    // A row that says by how much each pixel differs from the one before packs better.
    let differ = |r: &mut [u8], n: usize| (n..r.len()).rev().for_each(|i| r[i] = r[i].wrapping_sub(r[i - n]));
    let row = |y: usize| -> Vec<u8> {
        match &body {
            Body::Listed(l, bits) => l.row(wz, y, *bits),
            Body::Three(px) => {
                let mut r: Vec<u8> = px[y * wz..][..wz].iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
                differ(&mut r, 3);
                r
            }
            Body::Four(px) => {
                let mut r = px[y * wz..][..wz].as_flattened().to_vec();
                differ(&mut r, 4);
                r
            }
        }
    };
    let line = row(0).len().max(1);
    let each = ((1usize << 19) / line).clamp(1, h as usize);
    let strips: Vec<Vec<u8>> = (0..(h as usize).div_ceil(each))
        .into_par_iter()
        .map(|i| {
            let all: Vec<u8> = (i * each..((i + 1) * each).min(h as usize)).flat_map(row).collect();
            use std::io::Write;
            let mut z = flate2::write::ZlibEncoder::new(vec![], Compression::new(6));
            z.write_all(&all).and_then(|_| z.finish()).expect("writing to memory")
        })
        .collect();
    let mut out = b"II*\0\0\0\0\0".to_vec();
    let mut at = vec![];
    for s in &strips {
        at.push(out.len() as u32);
        out.extend(s);
        if out.len() % 2 == 1 {
            out.push(0);
        }
    }
    if out.len() > u32::MAX as usize - (1 << 24) {
        return Err("a TIFF file can be 4 GB at most".into());
    }
    let short = |id: u16, v: &[u16]| Tag { id, kind: 3, data: v.iter().flat_map(|n| n.to_le_bytes()).collect() };
    let long = |id: u16, v: &[u32]| Tag { id, kind: 4, data: v.iter().flat_map(|n| n.to_le_bytes()).collect() };
    let (bits, what): (Vec<u16>, u16) = match &body {
        Body::Listed(_, bits) => (vec![*bits as u16], 3),
        Body::Three(_) => (vec![8; 3], 2),
        Body::Four(_) => (vec![8; 4], 2),
    };
    let mut more = vec![
        long(256, &[w]),
        long(257, &[h]),
        short(258, &bits),
        short(259, &[8]),
        short(262, &[what]),
        long(273, &at),
        short(277, &[bits.len() as u16]),
        long(278, &[each as u32]),
        long(279, &strips.iter().map(|s| s.len() as u32).collect::<Vec<_>>()),
        short(284, &[1]),
        short(317, &[if what == 2 { 2 } else { 1 }]),
    ];
    if let Body::Four(_) = body {
        more.push(short(338, &[2]));
    }
    if let Body::Listed(l, bits) = &body {
        let n = 1 << bits;
        more.push(short(320, &(0..3).flat_map(|k| (0..n).map(move |i| l.colors.get(i).map_or(0, |c| c[k] as u16 * 257))).collect::<Vec<_>>()));
    }
    more.extend(tags.iter().filter(|t| matches!(t.id, exif::XMP | exif::ICC)).cloned());
    let here = out.len() as u32;
    out[4..8].copy_from_slice(&here.to_le_bytes());
    exif::lists(tags, more, &mut out);
    Ok(out)
}

// ---- TGA ----

pub fn tga(w: u32, h: u32, px: &[Px], o: &Options) -> Result<Vec<u8>, String> {
    let four = match o.depth {
        Depth::Auto => px.par_iter().any(|p| p[3] < 255),
        d => d == Depth::B32,
    };
    let n = if four { 4 } else { 3 };
    let mut out = vec![0, 0, if o.rle { 10 } else { 2 }, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    out.extend((w as u16).to_le_bytes());
    out.extend((h as u16).to_le_bytes());
    // The first row is the top one, and 8 of the bits say how much is covered.
    out.extend([n * 8, 0x20 | if four { 8 } else { 0 }]);
    let one = |p: &Px, to: &mut Vec<u8>| to.extend(&[p[2], p[1], p[0], p[3]][..n as usize]);
    let rows: Vec<Vec<u8>> = px
        .par_chunks(w as usize)
        .map(|row| {
            let mut to = Vec::with_capacity(row.len() * n as usize / 2);
            if !o.rle {
                row.iter().for_each(|p| one(p, &mut to));
                return to;
            }
            // Up to 128 of the same, or up to 128 that aren't; never from one row into the next.
            let mut at = 0;
            while at < row.len() {
                let same = row[at..].iter().take(128).take_while(|p| **p == row[at]).count();
                if same > 1 {
                    to.push(127 + same as u8);
                    one(&row[at], &mut to);
                    at += same;
                } else {
                    let rest = &row[at..row.len().min(at + 128)];
                    let many = rest.windows(2).position(|p| p[0] == p[1]).unwrap_or(rest.len());
                    to.push(many as u8 - 1);
                    rest[..many].iter().for_each(|p| one(p, &mut to));
                    at += many;
                }
            }
            to
        })
        .collect();
    rows.iter().for_each(|r| out.extend(r));
    // Nothing else in it, but by this it can be told what it is.
    out.extend([0; 8]);
    out.extend(b"TRUEVISION-XFILE.\0");
    Ok(out)
}

/// For files that can't be see-through: white shows where nothing is.
pub fn on_white(px: &[Px]) -> Vec<Px> {
    px.par_iter()
        .map(|[r, g, b, a]| {
            let a = *a as u32;
            let [r, g, b] = [r, g, b].map(|c| ((*c as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
            [r, g, b, 255]
        })
        .collect()
}
