//! DirectDraw Surface (.dds): the pictures games and 3D programs lay on their shapes. Most are kept
//! in blocks of 4 × 4 pixels that a graphics card reads as they are (BC1 to BC7); a file may carry
//! smaller copies of its picture (mip maps), or the six faces of a cube. Written in the 30 formats
//! Paint.NET offers, with the headers its files have; read in nearly any format there is, the first
//! picture of the file at its full size.

use super::{bc, exif, room, Options, Raw};
use crate::{effect::Stop, ops, raster::Raster, Px};
use rayon::prelude::*;
use std::borrow::Cow;

/// What a format keeps of each pixel, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Bc1,
    Bc2,
    Bc3,
    /// BC3 with red kept in the alpha's block, and no alpha.
    Rxgb,
    Bc4,
    Bc5,
    /// BC5 with each of the two from -1 to 1.
    Bc5s,
    Bc6h,
    Bc7,
    Bgra,
    Bgrx,
    Rgba,
    Rgbx,
    Bgr,
    /// 16 bits a pixel: 5 for each colour and one for alpha.
    A1,
    /// 4 bits for each.
    A4,
    /// 5, 6 and 5, and no alpha.
    R565,
    /// How bright, in 8 bits.
    L8,
    /// Red and green, 8 bits each.
    Rg8,
    /// Red and green from -1 to 1.
    Uv8,
    /// How bright, as a 32-bit float.
    R32f,
}

/// How the header names it.
#[derive(Clone, Copy, Debug)]
enum Name {
    Four(&'static [u8; 4]),
    /// Direct3D 10's number for it.
    Dxgi(u32),
    /// Direct3D 9's number.
    Number(u32),
    /// Which bits are which: the header's flags, bits a pixel, and red, green, blue and alpha.
    Masks(u32, u32, [u32; 4]),
}

#[derive(Debug)]
pub struct Format {
    pub label: &'static str,
    form: Form,
    name: Name,
}

const fn f(label: &'static str, form: Form, name: Name) -> Format {
    Format { label, form, name }
}

/// In the order they are offered.
pub const FORMATS: [Format; 30] = [
    f("BC1 (Linear, DXT1)", Form::Bc1, Name::Four(b"DXT1")),
    f("BC1 (sRGB, DX 10+)", Form::Bc1, Name::Dxgi(72)),
    f("BC2 (Linear, DXT3)", Form::Bc2, Name::Four(b"DXT3")),
    f("BC2 (sRGB, DX 10+)", Form::Bc2, Name::Dxgi(75)),
    f("BC3 (Linear, DXT5)", Form::Bc3, Name::Four(b"DXT5")),
    f("BC3 (sRGB, DX 10+)", Form::Bc3, Name::Dxgi(78)),
    f("BC3 (Linear, RXGB)", Form::Rxgb, Name::Four(b"RXGB")),
    f("BC4 (Linear, Unsigned)", Form::Bc4, Name::Four(b"BC4U")),
    f("BC4 (Linear, Unsigned, ATI1)", Form::Bc4, Name::Four(b"ATI1")),
    f("BC5 (Linear, Unsigned)", Form::Bc5, Name::Four(b"BC5U")),
    f("BC5 (Linear, Unsigned, ATI2)", Form::Bc5, Name::Four(b"ATI2")),
    f("BC5 (Linear, Signed)", Form::Bc5s, Name::Four(b"BC5S")),
    f("BC6H (Linear, Unsigned, DX 11+)", Form::Bc6h, Name::Dxgi(95)),
    f("BC7 (Linear, DX 11+)", Form::Bc7, Name::Dxgi(98)),
    f("BC7 (sRGB, DX 11+)", Form::Bc7, Name::Dxgi(99)),
    f("B8G8R8A8 (Linear, A8R8G8B8)", Form::Bgra, Name::Masks(0x41, 32, [0xff0000, 0xff00, 0xff, 0xff000000])),
    f("B8G8R8A8 (sRGB, DX 10+)", Form::Bgra, Name::Dxgi(91)),
    f("B8G8R8X8 (Linear, X8R8G8B8)", Form::Bgrx, Name::Masks(0x40, 32, [0xff0000, 0xff00, 0xff, 0])),
    f("B8G8R8X8 (sRGB, DX 10+)", Form::Bgrx, Name::Dxgi(93)),
    f("R8G8B8A8 (Linear, A8B8G8R8)", Form::Rgba, Name::Masks(0x41, 32, [0xff, 0xff00, 0xff0000, 0xff000000])),
    f("R8G8B8A8 (sRGB, DX 10+)", Form::Rgba, Name::Dxgi(29)),
    f("R8G8B8X8 (Linear, X8B8G8R8)", Form::Rgbx, Name::Masks(0x40, 32, [0xff, 0xff00, 0xff0000, 0])),
    f("B5G5R5A1 (Linear, A1R5G5B5)", Form::A1, Name::Masks(0x41, 16, [0x7c00, 0x3e0, 0x1f, 0x8000])),
    f("B4G4R4A4 (Linear, A4R4G4B4)", Form::A4, Name::Masks(0x41, 16, [0xf00, 0xf0, 0xf, 0xf000])),
    f("B5G6R5 (Linear, R5G6B5)", Form::R565, Name::Masks(0x40, 16, [0xf800, 0x7e0, 0x1f, 0])),
    f("B8G8R8 (Linear, R8G8B8)", Form::Bgr, Name::Masks(0x40, 24, [0xff0000, 0xff00, 0xff, 0])),
    f("R8 (Linear, Unsigned, L8)", Form::L8, Name::Masks(0x20000, 8, [0xff, 0, 0, 0])),
    f("R8G8 (Linear, Unsigned, A8L8)", Form::Rg8, Name::Masks(0x20001, 16, [0xff, 0, 0, 0xff00])),
    f("R8G8 (Linear, Signed, V8U8)", Form::Uv8, Name::Masks(0x80000, 16, [0xff, 0xff00, 0, 0])),
    f("R32 (Linear, Float)", Form::R32f, Name::Number(114)),
];

impl Format {
    /// Bytes for a block of 4 × 4 pixels, where it is kept in blocks.
    fn block(&self) -> Option<usize> {
        match self.form {
            Form::Bc1 | Form::Bc4 => Some(8),
            Form::Bc2 | Form::Bc3 | Form::Rxgb | Form::Bc5 | Form::Bc5s | Form::Bc6h | Form::Bc7 => Some(16),
            _ => None,
        }
    }

    /// Bytes for a pixel, where it isn't.
    fn bytes(&self) -> usize {
        match self.form {
            Form::Bgra | Form::Bgrx | Form::Rgba | Form::Rgbx | Form::R32f => 4,
            Form::Bgr => 3,
            Form::A1 | Form::A4 | Form::R565 | Form::Rg8 | Form::Uv8 => 2,
            Form::L8 => 1,
            _ => 0,
        }
    }

    /// What a pixel is off may be handed on to the next.
    pub fn dithers(&self) -> bool {
        matches!(self.form, Form::Bc1 | Form::Bc2 | Form::Bc3 | Form::Rxgb | Form::A1 | Form::A4 | Form::R565)
    }

    /// How long it may take can be chosen.
    pub fn has_speed(&self) -> bool {
        matches!(self.form, Form::Bc6h | Form::Bc7)
    }

    /// Which errors count most can be chosen.
    pub fn has_metric(&self) -> bool {
        matches!(self.form, Form::Bc1 | Form::Bc2 | Form::Bc3 | Form::Rxgb)
    }
}

/// How long BC6H and BC7 may take.
pub const SPEEDS: [&str; 3] = ["Fast", "Medium", "Slow"];

// ---- a cube's faces ----

/// Where each face is in a cross four across and three down, in the file's order (+X, −X, +Y, −Y,
/// +Z, −Z): row and column.
const ACROSS: [(u32, u32); 6] = [(1, 2), (1, 0), (0, 1), (2, 1), (1, 1), (1, 3)];
/// In one three across and four down: −Z hangs under +Z's lower neighbour, as it is.
const DOWN: [(u32, u32); 6] = [(1, 2), (1, 0), (0, 1), (2, 1), (1, 1), (3, 1)];

/// A face's size, and whether the cross stands upright, where the picture is a cube's six faces
/// laid out as one.
pub fn cross(w: u32, h: u32) -> Option<(u32, bool)> {
    if w % 4 == 0 && w / 4 * 3 == h {
        Some((w / 4, false))
    } else if w % 3 == 0 && w / 3 * 4 == h {
        Some((w / 3, true))
    } else {
        None
    }
}

fn face(px: &[Px], w: u32, s: u32, (row, col): (u32, u32)) -> Vec<Px> {
    let (w, s) = (w as usize, s as usize);
    (0..s).flat_map(|y| px[(row as usize * s + y) * w + col as usize * s..][..s].iter().copied()).collect()
}

// ---- writing ----

pub fn write(w: u32, h: u32, px: &[Px], o: &Options, stop: &Stop) -> Result<Vec<u8>, String> {
    let f = FORMATS.get(o.dds as usize).ok_or("there is no such DDS format")?;
    let cube = cross(w, h).filter(|_| o.cube);
    let (fw, fh, faces): (u32, u32, Vec<Cow<[Px]>>) = match cube {
        Some((s, down)) => (s, s, (if down { DOWN } else { ACROSS }).iter().map(|at| Cow::Owned(face(px, w, s, *at))).collect()),
        None => (w, h, vec![Cow::Borrowed(px)]),
    };
    // Each half the size of the one before, down to a single pixel.
    let levels = if o.mips { 32 - fw.max(fh).leading_zeros() } else { 1 };
    let mut out = header(f, fw, fh, levels, cube.is_some());
    for face in &faces {
        out.extend(level(f, fw, fh, face, o, stop)?);
        if levels > 1 {
            let whole = Raster::from_pixels(fw, fh, face);
            for l in 1..levels {
                let (lw, lh) = ((fw >> l).max(1), (fh >> l).max(1));
                let small = ops::resized(&whole, lw, lh, o.mip_sampling, o.mip_gamma).to_pixels();
                out.extend(level(f, lw, lh, &small, o, stop)?);
            }
        }
    }
    Ok(out)
}

fn header(f: &Format, w: u32, h: u32, levels: u32, cube: bool) -> Vec<u8> {
    // As Paint.NET's: it says it has a number of mip maps, but for two formats.
    let mut flags = match (f.block(), f.form) {
        (Some(_), _) => 0xa1007,
        (None, Form::Rgbx | Form::Bgr) => 0x100f,
        _ => 0x2100f,
    };
    if levels > 1 {
        flags |= 0x20000;
    }
    let pitch = match f.block() {
        Some(b) => (w.div_ceil(4) as u64 * h.div_ceil(4) as u64 * b as u64).min(u32::MAX as u64) as u32,
        None => w.saturating_mul(f.bytes() as u32),
    };
    let (kind, four, bits, masks) = match f.name {
        Name::Four(c) => (4, u32::from_le_bytes(*c), 0, [0; 4]),
        Name::Dxgi(_) => (4, u32::from_le_bytes(*b"DX10"), 0, [0; 4]),
        Name::Number(n) => (4, n, 0, [0; 4]),
        Name::Masks(k, b, m) => (k, 0, b, m),
    };
    let caps = 0x1000 | if levels > 1 { 0x400008 } else { 0 } | if cube { 0x8 } else { 0 };
    let mut v = vec![u32::from_le_bytes(*b"DDS "), 124, flags, h, w, pitch, 1, levels];
    v.extend([0; 11]);
    v.extend([32, kind, four, bits]);
    v.extend(masks);
    v.extend([caps, if cube { 0xfe00 } else { 0 }, 0, 0, 0]);
    if let Name::Dxgi(n) = f.name {
        v.extend([n, 3, if cube { 4 } else { 0 }, 1, 0]);
    }
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// One picture of the file, at one size.
fn level(f: &Format, w: u32, h: u32, px: &[Px], o: &Options, stop: &Stop) -> Result<Vec<u8>, String> {
    let (w, h) = (w as usize, h as usize);
    let dither = o.dds_dither && f.dithers();
    if let Some(size) = f.block() {
        let m = if o.uniform { bc::Metric::UNIFORM } else { bc::Metric::PERCEPTUAL };
        let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
        // BC1's holes: what covers less than half, or with dithering as many as the alpha asks for,
        // spread as dots.
        let solid: Vec<bool> = match f.form {
            Form::Bc1 if dither => few_bits(w, h, px, [0, 0, 0, 1], true).iter().map(|q| q[3] == 1).collect(),
            Form::Bc1 => px.iter().map(|p| p[3] >= 128).collect(),
            _ => vec![],
        };
        let rows: Option<Vec<Vec<u8>>> = (0..bh)
            .into_par_iter()
            .map(|by| {
                if stop.on() {
                    return None;
                }
                let mut row = Vec::with_capacity(bw * size);
                for bx in 0..bw {
                    // Past the picture's edge, its last pixels again.
                    let at = |i: usize| (by * 4 + i / 4).min(h - 1) * w + (bx * 4 + i % 4).min(w - 1);
                    let b: bc::Block = std::array::from_fn(|i| px[at(i)]);
                    let holes = if solid.is_empty() { 0 } else { (0..16).filter(|i| !solid[at(*i)]).fold(0u16, |h, i| h | 1 << i) };
                    packed(f.form, &b, holes, dither, m, o.dds_speed, &mut row);
                }
                Some(row)
            })
            .collect();
        return rows.map(|r| r.concat()).ok_or_else(String::new);
    }
    let lum = |p: &Px| 0.2125 * p[0] as f32 + 0.7154 * p[1] as f32 + 0.0721 * p[2] as f32;
    let sn = |v: u8| ((v as f32 / 255.0 * 2.0 - 1.0) * 127.0).round() as i8 as u8;
    let few = |bits: [u32; 4], pack: fn([u32; 4]) -> u16| few_bits(w, h, px, bits, dither).into_iter().flat_map(|q| pack(q).to_le_bytes()).collect();
    Ok(match f.form {
        Form::Bgra => px.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
        Form::Bgrx => px.iter().flat_map(|p| [p[2], p[1], p[0], 0]).collect(),
        Form::Rgba => px.iter().flat_map(|p| *p).collect(),
        Form::Rgbx => px.iter().flat_map(|p| [p[0], p[1], p[2], 0]).collect(),
        Form::Bgr => px.iter().flat_map(|p| [p[2], p[1], p[0]]).collect(),
        Form::L8 => px.iter().map(|p| lum(p).round() as u8).collect(),
        Form::Rg8 => px.iter().flat_map(|p| [p[0], p[1]]).collect(),
        Form::Uv8 => px.iter().flat_map(|p| [sn(p[0]), sn(p[1])]).collect(),
        Form::R32f => px.iter().flat_map(|p| (lum(p) / 255.0).to_le_bytes()).collect(),
        Form::A1 => few([5, 5, 5, 1], |q| (q[3] << 15 | q[0] << 10 | q[1] << 5 | q[2]) as u16),
        Form::A4 => few([4, 4, 4, 4], |q| (q[3] << 12 | q[0] << 8 | q[1] << 4 | q[2]) as u16),
        Form::R565 => few([5, 6, 5, 0], |q| (q[0] << 11 | q[1] << 5 | q[2]) as u16),
        _ => unreachable!("kept in blocks"),
    })
}

fn packed(form: Form, b: &bc::Block, holes: u16, dither: bool, m: bc::Metric, speed: u8, out: &mut Vec<u8>) {
    let rgb = b.map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]);
    let one = |k: usize| b.map(|p| p[k] as f32);
    let signed = |k: usize| b.map(|p| (p[k] as f32 / 255.0 * 2.0 - 1.0) * 127.0);
    match form {
        Form::Bc1 => out.extend(bc::color(&rgb, holes, true, m, dither)),
        Form::Bc2 => {
            out.extend(bc::alpha4(&one(3), dither));
            out.extend(bc::color(&rgb, 0, false, m, dither));
        }
        Form::Bc3 => {
            out.extend(bc::channel(&one(3), false));
            out.extend(bc::color(&rgb, 0, false, m, dither));
        }
        Form::Rxgb => {
            out.extend(bc::channel(&one(0), false));
            out.extend(bc::color(&rgb.map(|p| [0.0, p[1], p[2]]), 0, false, m, dither));
        }
        Form::Bc4 => out.extend(bc::channel(&one(0), false)),
        Form::Bc5 => {
            out.extend(bc::channel(&one(0), false));
            out.extend(bc::channel(&one(1), false));
        }
        Form::Bc5s => {
            out.extend(bc::channel(&signed(0), true));
            out.extend(bc::channel(&signed(1), true));
        }
        Form::Bc6h => out.extend(bc::bc6h(&rgb.map(|p| p.map(|x| x / 255.0)), speed)),
        Form::Bc7 => out.extend(bc::bc7(b, speed)),
        _ => unreachable!("not kept in blocks"),
    }
}

/// Each pixel's red, green, blue and alpha in so many bits (none: left out). Where `dither`, what
/// each is off is handed on to the pixels after it (Floyd and Steinberg's shares).
fn few_bits(w: usize, h: usize, px: &[Px], bits: [u32; 4], dither: bool) -> Vec<[u32; 4]> {
    let top = bits.map(|b| ((1u32 << b) - 1) as f32);
    let mut out = vec![[0u32; 4]; w * h];
    let (mut this, mut next) = (vec![[0f32; 4]; w + 2], vec![[0f32; 4]; w + 2]);
    for y in 0..h {
        for x in 0..w {
            let p = px[y * w + x];
            for k in (0..4).filter(|k| bits[*k] > 0) {
                let want = p[k] as f32 + this[x + 1][k];
                let v = (want / 255.0 * top[k]).round().clamp(0.0, top[k]);
                out[y * w + x][k] = v as u32;
                if dither {
                    let off = want - v * 255.0 / top[k];
                    this[x + 2][k] += off * 7.0 / 16.0;
                    next[x][k] += off * 3.0 / 16.0;
                    next[x + 1][k] += off * 5.0 / 16.0;
                    next[x + 2][k] += off / 16.0;
                }
            }
        }
        std::mem::swap(&mut this, &mut next);
        next.iter_mut().for_each(|c| *c = [0.0; 4]);
    }
    out
}

// ---- reading ----

/// How a pixel's numbers are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Num {
    Unsigned,
    /// From -1 to 1, shown from 0 to 255.
    Signed,
    Float,
}

#[derive(Clone, Copy, Debug)]
enum Src {
    Bc1,
    /// `pre`: the colours are multiplied by the alpha (DXT2, DXT4).
    Bc2 { pre: bool },
    Bc3 { pre: bool },
    Rxgb,
    Bc4 { signed: bool },
    Bc5 { signed: bool },
    Bc6h { signed: bool },
    Bc7,
    /// Bytes a pixel, how its numbers are read, and where red, green, blue and alpha are in it:
    /// first bit and how many (none: not there). `grey`: red is all there is, and is grey.
    Bits { bytes: usize, num: Num, at: [(u32, u32); 4], grey: bool },
    /// Three floats of 11, 11 and 10 bits.
    Small,
    /// Three of 9 bits with one exponent.
    Shared,
}

impl Src {
    fn block(&self) -> Option<usize> {
        match self {
            Src::Bc1 | Src::Bc4 { .. } => Some(8),
            Src::Bits { .. } | Src::Small | Src::Shared => None,
            _ => Some(16),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Src::Bits { bytes, .. } => *bytes,
            _ => 4,
        }
    }

    /// Bytes of one picture that size.
    fn size(&self, w: u32, h: u32) -> usize {
        match self.block() {
            Some(b) => w.div_ceil(4).max(1) as usize * h.div_ceil(4).max(1) as usize * b,
            None => w as usize * h as usize * self.bytes(),
        }
    }
}

/// Red, green, blue and alpha in so many bits each, packed from the lowest.
const fn packed4(bytes: usize, num: Num, bits: [u32; 4]) -> Src {
    let at = [(0, bits[0]), (bits[0], bits[1]), (bits[0] + bits[1], bits[2]), (bits[0] + bits[1] + bits[2], bits[3])];
    Src::Bits { bytes, num, at, grey: false }
}

const fn grey(bytes: usize, num: Num) -> Src {
    Src::Bits { bytes, num, at: [(0, bytes as u32 * 8), (0, 0), (0, 0), (0, 0)], grey: true }
}

/// Direct3D 10's numbers.
fn dxgi(n: u32) -> Option<Src> {
    use Num::*;
    Some(match n {
        1 | 2 => packed4(16, Float, [32; 4]),
        5 | 6 => packed4(12, Float, [32, 32, 32, 0]),
        9 | 11 => packed4(8, Unsigned, [16; 4]),
        10 => packed4(8, Float, [16; 4]),
        13 => packed4(8, Signed, [16; 4]),
        15 | 16 => packed4(8, Float, [32, 32, 0, 0]),
        23 | 24 => packed4(4, Unsigned, [10, 10, 10, 2]),
        26 => Src::Small,
        27..=29 => packed4(4, Unsigned, [8; 4]),
        31 => packed4(4, Signed, [8; 4]),
        33 | 35 => packed4(4, Unsigned, [16, 16, 0, 0]),
        34 => packed4(4, Float, [16, 16, 0, 0]),
        37 => packed4(4, Signed, [16, 16, 0, 0]),
        39 | 41 => grey(4, Float),
        48 | 49 => packed4(2, Unsigned, [8, 8, 0, 0]),
        51 => packed4(2, Signed, [8, 8, 0, 0]),
        53 | 56 => grey(2, Unsigned),
        54 => grey(2, Float),
        58 => grey(2, Signed),
        60 | 61 => grey(1, Unsigned),
        63 => grey(1, Signed),
        65 => Src::Bits { bytes: 1, num: Unsigned, at: [(0, 0), (0, 0), (0, 0), (0, 8)], grey: false },
        67 => Src::Shared,
        70..=72 => Src::Bc1,
        73..=75 => Src::Bc2 { pre: false },
        76..=78 => Src::Bc3 { pre: false },
        79 | 80 => Src::Bc4 { signed: false },
        81 => Src::Bc4 { signed: true },
        82 | 83 => Src::Bc5 { signed: false },
        84 => Src::Bc5 { signed: true },
        85 => Src::Bits { bytes: 2, num: Unsigned, at: [(11, 5), (5, 6), (0, 5), (0, 0)], grey: false },
        86 => Src::Bits { bytes: 2, num: Unsigned, at: [(10, 5), (5, 5), (0, 5), (15, 1)], grey: false },
        87 | 90 | 91 => Src::Bits { bytes: 4, num: Unsigned, at: [(16, 8), (8, 8), (0, 8), (24, 8)], grey: false },
        88 | 92 | 93 => Src::Bits { bytes: 4, num: Unsigned, at: [(16, 8), (8, 8), (0, 8), (0, 0)], grey: false },
        94 | 95 => Src::Bc6h { signed: false },
        96 => Src::Bc6h { signed: true },
        97..=99 => Src::Bc7,
        115 => Src::Bits { bytes: 2, num: Unsigned, at: [(8, 4), (4, 4), (0, 4), (12, 4)], grey: false },
        _ => return None,
    })
}

/// Direct3D 9's names and numbers.
fn four(c: &[u8; 4]) -> Option<Src> {
    use Num::*;
    Some(match c {
        b"DXT1" => Src::Bc1,
        b"DXT2" => Src::Bc2 { pre: true },
        b"DXT3" => Src::Bc2 { pre: false },
        b"DXT4" => Src::Bc3 { pre: true },
        b"DXT5" => Src::Bc3 { pre: false },
        b"RXGB" => Src::Rxgb,
        b"ATI1" | b"BC4U" => Src::Bc4 { signed: false },
        b"BC4S" => Src::Bc4 { signed: true },
        b"ATI2" | b"BC5U" => Src::Bc5 { signed: false },
        b"BC5S" => Src::Bc5 { signed: true },
        _ => match u32::from_le_bytes(*c) {
            36 => packed4(8, Unsigned, [16; 4]),
            110 => packed4(8, Signed, [16; 4]),
            111 => grey(2, Float),
            112 => packed4(4, Float, [16, 16, 0, 0]),
            113 => packed4(8, Float, [16; 4]),
            114 => grey(4, Float),
            115 => packed4(8, Float, [32, 32, 0, 0]),
            116 => packed4(16, Float, [32; 4]),
            _ => return None,
        },
    })
}

/// Where the header names which bits are which.
fn masks(flags: u32, bits: u32, m: [u32; 4]) -> Option<Src> {
    let at = |m: u32| if m == 0 { (0, 0) } else { (m.trailing_zeros(), (m >> m.trailing_zeros()).trailing_ones()) };
    let bytes = match bits {
        8 | 16 | 24 | 32 => bits as usize / 8,
        _ => return None,
    };
    let alpha = if flags & 0x3 != 0 { at(m[3]) } else { (0, 0) };
    Some(if flags & 0x20000 != 0 {
        // Read as Paint.NET reads it: two of 8 bits are red and green, where it says light and alpha.
        if flags & 1 != 0 && bits == 16 && m[0] == 0xff && m[3] == 0xff00 {
            Src::Bits { bytes, num: Num::Unsigned, at: [at(m[0]), alpha, (0, 0), (0, 0)], grey: false }
        } else {
            Src::Bits { bytes, num: Num::Unsigned, at: [at(m[0]), (0, 0), (0, 0), alpha], grey: true }
        }
    } else if flags & 0x80000 != 0 {
        Src::Bits { bytes, num: Num::Signed, at: [at(m[0]), at(m[1]), at(m[2]), (0, 0)], grey: false }
    } else if flags & 0x40 != 0 {
        Src::Bits { bytes, num: Num::Unsigned, at: [at(m[0]), at(m[1]), at(m[2]), alpha], grey: false }
    } else if flags & 0x2 != 0 {
        Src::Bits { bytes, num: Num::Unsigned, at: [(0, 0), (0, 0), (0, 0), alpha], grey: false }
    } else {
        return None;
    })
}

pub(super) fn read(d: &[u8]) -> Result<Raw, String> {
    let n = |at: usize| d.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().expect("four")));
    if d.len() < 128 || &d[..4] != b"DDS " {
        return Err("it isn't a DDS file".into());
    }
    let (flags, h, w) = (n(8), n(12), n(16));
    let (kind, bits) = (n(80), n(88));
    let code: &[u8; 4] = d[84..88].try_into().expect("four");
    let (caps, caps2) = (n(108), n(112));
    let mips = if n(28) > 1 && (flags & 0x20000 != 0 || caps & 0x400000 != 0) { n(28) } else { 1 };
    let what = |s: Option<Src>, name: String| s.ok_or(format!("thrivePaint can't open DDS files of this format ({name})"));
    // Which faces of a cube it has, in the file's order, and how many pictures.
    let (src, start, faces, pages) = if kind & 4 != 0 && code == b"DX10" {
        let (format, dim, misc, many) = (n(128), n(132), n(136), n(140).max(1));
        let cube = misc & 4 != 0;
        let pages = if dim == 4 { n(24).max(1) } else { many };
        (what(dxgi(format), format!("DXGI {format}"))?, 148, if cube { 0x3f } else { 0 }, pages)
    } else {
        let src = if kind & 4 != 0 {
            let shown = if code.iter().all(|c| c.is_ascii_alphanumeric()) { String::from_utf8_lossy(code).into_owned() } else { u32::from_le_bytes(*code).to_string() };
            what(four(code), shown)?
        } else {
            what(masks(kind, bits, [n(92), n(96), n(100), n(104)]), format!("{bits} bits"))?
        };
        let cube = caps2 & 0x200 != 0;
        let faces = if !cube { 0 } else if caps2 & 0xfc00 == 0 { 0x3f } else { caps2 >> 10 & 0x3f };
        let pages = if caps2 & 0x200000 != 0 { n(24).max(1) } else { 1 };
        (src, 128, faces, pages)
    };
    let one = src.size(w, h);
    let short = || "the file ends before its picture does".to_string();
    if faces == 0 {
        room(w as u64, h as u64)?;
        let data = d.get(start..).and_then(|d| d.get(..one)).ok_or_else(short)?;
        let px = decode(src, w as usize, h as usize, data);
        return Ok(raw(w, h, &px, pages));
    }
    // A cube: its faces laid out as a cross four across and three down, as Paint.NET shows it.
    if w != h {
        return Err(format!("its cube's faces are {w} by {h} pixels, not square"));
    }
    room(w as u64 * 4, h as u64 * 3)?;
    let chain: usize = (0..mips.min(32)).map(|l| src.size((w >> l).max(1), (h >> l).max(1))).sum();
    let (s, wide) = (w as usize, w as usize * 4);
    let mut px = vec![[0u8; 4]; wide * s * 3];
    for (k, i) in (0..6).filter(|i| faces >> i & 1 == 1).enumerate() {
        let at = start + k * chain;
        let data = d.get(at..).and_then(|d| d.get(..one)).ok_or_else(short)?;
        let one = decode(src, s, s, data);
        let (row, col) = ACROSS[i];
        for y in 0..s {
            let to = (row as usize * s + y) * wide + col as usize * s;
            px[to..to + s].copy_from_slice(&one[y * s..][..s]);
        }
    }
    Ok(raw(w * 4, h * 3, &px, pages))
}

fn raw(w: u32, h: u32, px: &[Px], pages: u32) -> Raw {
    Raw { px: Raster::from_pixels(w, h, px), parts: exif::Parts::default(), words: vec![], dpi: None, pages, upright: false }
}

fn byte(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn half(h: u16) -> f32 {
    let (e, m) = ((h >> 10) & 31, (h & 1023) as f32);
    let v = match e {
        0 => m * 5.9604645e-8,
        31 => f32::INFINITY,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15),
    };
    if h >> 15 == 1 { -v } else { v }
}

/// A float of so many bits with 5 of exponent and no sign (R11G11B10).
fn small(v: u32, man: u32) -> f32 {
    let (e, m) = (v >> man, (v & ((1 << man) - 1)) as f32 / (1u32 << man) as f32);
    match e {
        0 => m * 2f32.powi(-14),
        31 => f32::INFINITY,
        _ => (1.0 + m) * 2f32.powi(e as i32 - 15),
    }
}

/// One picture's pixels, from as many bytes as it takes.
fn decode(src: Src, w: usize, h: usize, d: &[u8]) -> Vec<Px> {
    let mut px = vec![[0u8; 4]; w * h];
    let Some(size) = src.block() else {
        let each = src.bytes();
        px.par_chunks_mut(w).zip(d.par_chunks(w * each)).for_each(|(to, from)| {
            for (to, p) in to.iter_mut().zip(from.chunks_exact(each)) {
                *to = pixel(src, p);
            }
        });
        return px;
    };
    let bw = w.div_ceil(4);
    px.par_chunks_mut(w * 4).zip(d.par_chunks(bw * size)).for_each(|(rows, blocks)| {
        let lines = rows.len() / w;
        for (bx, b) in blocks.chunks_exact(size).enumerate() {
            let got = block(src, b);
            for y in 0..lines {
                for x in 0..4.min(w - bx * 4) {
                    rows[y * w + bx * 4 + x] = got[y * 4 + x];
                }
            }
        }
    });
    px
}

fn block(src: Src, b: &[u8]) -> [Px; 16] {
    let mut out = [0u8; 64];
    let mut f = [0f32; 48];
    let rgba = |o: &[u8; 64]| -> [Px; 16] { std::array::from_fn(|i| o[i * 4..i * 4 + 4].try_into().expect("four")) };
    let unorm = |v: f32, signed: bool| byte(if signed { (v + 1.0) / 2.0 } else { v });
    match src {
        Src::Bc1 => {
            bcdec_rs::bc1(b, &mut out, 16);
            rgba(&out)
        }
        Src::Bc2 { pre } | Src::Bc3 { pre } => {
            if matches!(src, Src::Bc2 { .. }) {
                bcdec_rs::bc2(b, &mut out, 16)
            } else {
                bcdec_rs::bc3(b, &mut out, 16)
            }
            let mut px = rgba(&out);
            if pre {
                px.iter_mut().filter(|p| p[3] > 0).for_each(|p| (0..3).for_each(|k| p[k] = (p[k] as u32 * 255 / p[3] as u32).min(255) as u8));
            }
            px
        }
        Src::Rxgb => {
            bcdec_rs::bc3(b, &mut out, 16);
            rgba(&out).map(|p| [p[3], p[1], p[2], 255])
        }
        Src::Bc4 { signed } => {
            bcdec_rs::bc4_float(b, &mut f[..16], 4, signed);
            std::array::from_fn(|i| {
                let v = unorm(f[i], signed);
                [v, v, v, 255]
            })
        }
        Src::Bc5 { signed } => {
            bcdec_rs::bc5_float(b, &mut f[..32], 8, signed);
            let none = if signed { 128 } else { 0 };
            std::array::from_fn(|i| [unorm(f[2 * i], signed), unorm(f[2 * i + 1], signed), none, 255])
        }
        Src::Bc6h { signed } => {
            bcdec_rs::bc6h_float(b, &mut f, 12, signed);
            std::array::from_fn(|i| [byte(f[3 * i]), byte(f[3 * i + 1]), byte(f[3 * i + 2]), 255])
        }
        Src::Bc7 => {
            bcdec_rs::bc7(b, &mut out, 16);
            rgba(&out)
        }
        _ => unreachable!("kept in blocks"),
    }
}

fn pixel(src: Src, p: &[u8]) -> Px {
    let v = p.iter().rev().fold(0u128, |v, b| v << 8 | *b as u128);
    match src {
        Src::Small => {
            let v = v as u32;
            [byte(small(v & 0x7ff, 6)), byte(small(v >> 11 & 0x7ff, 6)), byte(small(v >> 22, 5)), 255]
        }
        Src::Shared => {
            let v = v as u32;
            let scale = 2f32.powi((v >> 27) as i32 - 24);
            [byte((v & 0x1ff) as f32 * scale), byte((v >> 9 & 0x1ff) as f32 * scale), byte((v >> 18 & 0x1ff) as f32 * scale), 255]
        }
        Src::Bits { num, at, grey, .. } => {
            let get = |k: usize, none: u8| -> u8 {
                let (o, n) = at[k];
                if n == 0 || n > 32 {
                    return none;
                }
                let raw = (v >> o) as u64 & ((1u64 << n) - 1);
                match num {
                    Num::Unsigned => byte(raw as f32 / ((1u64 << n) - 1) as f32),
                    Num::Signed => {
                        let s = ((raw << (64 - n)) as i64 >> (64 - n)) as f32;
                        byte(((s / ((1u64 << (n - 1)) - 1) as f32).max(-1.0) + 1.0) / 2.0)
                    }
                    Num::Float => match n {
                        16 => byte(half(raw as u16)),
                        32 => byte(f32::from_bits(raw as u32)),
                        _ => none,
                    },
                }
            };
            let none = if num == Num::Signed { 128 } else { 0 };
            let (r, a) = (get(0, none), get(3, 255));
            if grey { [r, r, r, a] } else { [r, get(1, none), get(2, none), a] }
        }
        _ => unreachable!("not kept in blocks"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{Kind, Options};

    /// Smooth and hard parts, a see-through edge and a half see-through one, cut through blocks.
    fn picture(w: u32, h: u32) -> Vec<Px> {
        (0..h)
            .flat_map(|y| {
                (0..w).map(move |x| {
                    let b = if (x / 5 + y / 5) % 2 == 0 { 40 } else { 220 };
                    let a = if x < 3 { 0 } else if x < 8 { 128 } else { 255 };
                    [(x * 255 / (w - 1)) as u8, (y * 255 / (h - 1)) as u8, b, a]
                })
            })
            .collect()
    }

    fn with(i: usize) -> Options {
        Options { dds: i as u8, ..Options::of(Kind::Dds) }
    }

    fn n(d: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    }

    /// Paint.NET's headers for a picture 130 × 98, in its 30 formats: flags, pitch, the pixel
    /// format's flags, name, bits and masks, and Direct3D 10's number.
    const PAINT_NET: [[u32; 10]; 30] = [
        [0xa1007, 6600, 0x4, 0x31545844, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 6600, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 72],
        [0xa1007, 13200, 0x4, 0x33545844, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 13200, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 75],
        [0xa1007, 13200, 0x4, 0x35545844, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 13200, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 78],
        [0xa1007, 13200, 0x4, 0x42475852, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 6600, 0x4, 0x55344342, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 6600, 0x4, 0x31495441, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 13200, 0x4, 0x55354342, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 13200, 0x4, 0x32495441, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 13200, 0x4, 0x53354342, 0, 0x0, 0x0, 0x0, 0x0, 0],
        [0xa1007, 13200, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 95],
        [0xa1007, 13200, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 98],
        [0xa1007, 13200, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 99],
        [0x2100f, 520, 0x41, 0x0, 32, 0xff0000, 0xff00, 0xff, 0xff000000, 0],
        [0x2100f, 520, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 91],
        [0x2100f, 520, 0x40, 0x0, 32, 0xff0000, 0xff00, 0xff, 0x0, 0],
        [0x2100f, 520, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 93],
        [0x2100f, 520, 0x41, 0x0, 32, 0xff, 0xff00, 0xff0000, 0xff000000, 0],
        [0x2100f, 520, 0x4, 0x30315844, 0, 0x0, 0x0, 0x0, 0x0, 29],
        [0x100f, 520, 0x40, 0x0, 32, 0xff, 0xff00, 0xff0000, 0x0, 0],
        [0x2100f, 260, 0x41, 0x0, 16, 0x7c00, 0x3e0, 0x1f, 0x8000, 0],
        [0x2100f, 260, 0x41, 0x0, 16, 0xf00, 0xf0, 0xf, 0xf000, 0],
        [0x2100f, 260, 0x40, 0x0, 16, 0xf800, 0x7e0, 0x1f, 0x0, 0],
        [0x100f, 390, 0x40, 0x0, 24, 0xff0000, 0xff00, 0xff, 0x0, 0],
        [0x2100f, 130, 0x20000, 0x0, 8, 0xff, 0x0, 0x0, 0x0, 0],
        [0x2100f, 260, 0x20001, 0x0, 16, 0xff, 0x0, 0x0, 0xff00, 0],
        [0x2100f, 260, 0x80000, 0x0, 16, 0xff, 0xff00, 0x0, 0x0, 0],
        [0x2100f, 520, 0x4, 0x72, 0, 0x0, 0x0, 0x0, 0x0, 0],
    ];

    #[test]
    fn headers_as_paint_nets() {
        let px = picture(130, 98);
        for (i, want) in PAINT_NET.iter().enumerate() {
            let d = write(130, 98, &px, &with(i), &Stop::default()).unwrap();
            let got = [n(&d, 8), n(&d, 20), n(&d, 80), n(&d, 84), n(&d, 88), n(&d, 92), n(&d, 96), n(&d, 100), n(&d, 104), if want[9] > 0 { n(&d, 128) } else { 0 }];
            assert_eq!(&got, want, "{}", FORMATS[i].label);
            assert_eq!([n(&d, 4), n(&d, 12), n(&d, 16), n(&d, 24), n(&d, 28), n(&d, 108), n(&d, 112)], [124, 98, 130, 1, 1, 0x1000, 0]);
            assert!(d[32..76].iter().all(|b| *b == 0));
            let start = if want[9] > 0 { 148 } else { 128 };
            if want[9] > 0 {
                assert_eq!([n(&d, 132), n(&d, 136), n(&d, 140), n(&d, 144)], [3, 0, 1, 0]);
            }
            let body = FORMATS[i].block().map_or(130 * 98 * FORMATS[i].bytes(), |b| 33 * 25 * b);
            assert_eq!(d.len(), start + body, "{}", FORMATS[i].label);
        }
    }

    /// Each format read back as Paint.NET reads it.
    #[test]
    fn every_format_back() {
        let (w, h) = (37, 21);
        let px = picture(w, h);
        let lum = |p: Px| (0.2125 * p[0] as f32 + 0.7154 * p[1] as f32 + 0.0721 * p[2] as f32).round() as u8;
        for (i, f) in FORMATS.iter().enumerate() {
            // Without dithering, which takes some pixels' alpha for their neighbours'.
            let d = write(w, h, &px, &Options { dds_dither: false, ..with(i) }, &Stop::default()).unwrap();
            let back = read(&d).unwrap();
            assert_eq!((back.px.w, back.px.h, back.pages), (w, h, 1));
            let got = back.px.to_pixels();
            let want: Vec<Px> = px
                .iter()
                .map(|&p| match f.form {
                    Form::Bc1 | Form::A1 => [p[0], p[1], p[2], if p[3] < 128 { 0 } else { 255 }],
                    Form::Rxgb | Form::Bc6h | Form::Bgrx | Form::Rgbx | Form::Bgr | Form::R565 => [p[0], p[1], p[2], 255],
                    Form::Bc4 => [p[0], p[0], p[0], 255],
                    Form::L8 | Form::R32f => [lum(p); 3].into_iter().chain([255]).collect::<Vec<_>>().try_into().unwrap(),
                    Form::Bc5 | Form::Rg8 => [p[0], p[1], 0, 255],
                    Form::Bc5s | Form::Uv8 => [p[0], p[1], 128, 255],
                    _ => p,
                })
                .collect();
            // Where nothing shows, the colour doesn't count.
            let off: Vec<u32> = want.iter().zip(&got).flat_map(|(a, b)| (0..4).filter(|k| *k == 3 || a[3] > 0).map(|k| a[k].abs_diff(b[k]) as u32).collect::<Vec<_>>()).collect();
            let (most, mean) = (*off.iter().max().unwrap(), off.iter().sum::<u32>() as f32 / off.len() as f32);
            let exact = f.block().is_none() && !f.dithers();
            if exact {
                assert!(most <= 1, "{}: {most}", f.label);
            } else {
                assert!(mean <= 7.0, "{}: off by {mean} on average", f.label);
            }
        }
        // With it, where alpha is half, about half the pixels are there, as dots, where one bit tells.
        for i in [0, 22] {
            let got = read(&write(w, h, &px, &with(i), &Stop::default()).unwrap()).unwrap().px.to_pixels();
            let band: Vec<u8> = (0..h as usize).flat_map(|y| (3..8).map(move |x| y * w as usize + x)).map(|at| got[at][3]).collect();
            let there = band.iter().filter(|a| **a == 255).count() as f32 / band.len() as f32;
            assert!((0.4..=0.6).contains(&there), "{}: {there}", FORMATS[i].label);
            assert!(got.iter().enumerate().all(|(at, p)| at % w as usize >= 3 || p[3] == 0));
        }
    }

    #[test]
    fn mip_maps() {
        let (w, h) = (37, 21);
        let px = picture(w, h);
        for i in [0, 13, 19, 25] {
            let d = write(w, h, &px, &Options { mips: true, ..with(i) }, &Stop::default()).unwrap();
            assert_eq!(n(&d, 28), 6);
            assert_eq!(n(&d, 108), 0x401008);
            assert_ne!(n(&d, 8) & 0x20000, 0);
            let f = &FORMATS[i];
            let sizes = [(37, 21), (18, 10), (9, 5), (4, 2), (2, 1), (1, 1)];
            let body: usize = sizes.iter().map(|(w, h)| f.block().map_or(w * h * f.bytes(), |b| (w + 3) / 4 * ((h + 3) / 4) * b)).sum();
            let start = if matches!(f.name, Name::Dxgi(_)) { 148 } else { 128 };
            assert_eq!(d.len(), start + body, "{}", f.label);
            // Only the largest is read.
            let back = read(&d).unwrap();
            assert_eq!((back.px.w, back.px.h), (w, h));
        }
        // The smallest of a flat picture is that colour.
        let flat = vec![[200, 100, 50, 255]; 64 * 32];
        let d = write(64, 32, &flat, &Options { mips: true, ..with(19) }, &Stop::default()).unwrap();
        assert_eq!(&d[d.len() - 4..], &[200, 100, 50, 255]);
    }

    #[test]
    fn cubes() {
        // Each face its own colour, and the empty corners another.
        let s = 8u32;
        let colors: [Px; 6] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 0, 255], [0, 255, 255, 255], [255, 0, 255, 255]];
        let lay = |w: u32, h: u32, at: &[(u32, u32); 6]| -> Vec<Px> {
            (0..h).flat_map(|y| (0..w).map(move |x| at.iter().position(|(r, c)| (y / s, x / s) == (*r, *c)).map_or([9, 9, 9, 255], |i| colors[i]))).collect()
        };
        for (w, h, at) in [(4 * s, 3 * s, ACROSS), (3 * s, 4 * s, DOWN)] {
            let px = lay(w, h, &at);
            let d = write(w, h, &px, &Options { cube: true, ..with(19) }, &Stop::default()).unwrap();
            assert_eq!([n(&d, 12), n(&d, 16), n(&d, 108), n(&d, 112)], [s, s, 0x1008, 0xfe00]);
            assert_eq!(d.len(), 128 + 6 * (s * s * 4) as usize);
            // Faces in the file's order.
            for (k, c) in colors.iter().enumerate() {
                assert_eq!(&d[128 + k * (s * s * 4) as usize..][..4], c);
            }
            // Read back as a cross four across, with nothing in the corners.
            let back = read(&d).unwrap();
            assert_eq!((back.px.w, back.px.h), (4 * s, 3 * s));
            let got = back.px.to_pixels();
            let want: Vec<Px> = lay(4 * s, 3 * s, &ACROSS).into_iter().map(|p| if p == [9, 9, 9, 255] { [0; 4] } else { p }).collect();
            assert!(got == want);
            // As DX10, and with mip maps.
            let d = write(w, h, &px, &Options { cube: true, mips: true, ..with(20) }, &Stop::default()).unwrap();
            assert_eq!([n(&d, 108), n(&d, 112), n(&d, 136), n(&d, 140)], [0x401008, 0xfe00, 4, 1]);
            let got = read(&d).unwrap().px.to_pixels();
            assert!(got == want);
        }
        // Not a cross: the picture as it is.
        let d = write(30, 20, &picture(30, 20), &Options { cube: true, ..with(19) }, &Stop::default()).unwrap();
        assert_eq!([n(&d, 12), n(&d, 16), n(&d, 112)], [20, 30, 0]);
    }

    /// Formats Paint.NET doesn't write, as other programs do.
    #[test]
    fn other_formats() {
        let head = |w: u32, h: u32, kind: u32, four: &[u8; 4], bits: u32, masks: [u32; 4]| -> Vec<u8> {
            let mut v = vec![u32::from_le_bytes(*b"DDS "), 124, 0x100f, h, w, 0, 0, 0];
            v.extend([0; 11]);
            v.extend([32, kind, u32::from_le_bytes(*four), bits]);
            v.extend(masks);
            v.extend([0x1000, 0, 0, 0, 0]);
            v.iter().flat_map(|x| x.to_le_bytes()).collect()
        };
        let dx10 = |w, h, format: u32| -> Vec<u8> {
            let mut d = head(w, h, 4, b"DX10", 0, [0; 4]);
            d.extend([format, 3, 0, 1, 0].iter().flat_map(|x: &u32| x.to_le_bytes()));
            d
        };
        // Half floats, past 1 and below 0.
        let mut d = dx10(2, 1, 10);
        for v in [0x3c00u16, 0x3800, 0x0000, 0x3c00, 0x4000, 0xbc00, 0x3400, 0x3a00] {
            d.extend(v.to_le_bytes());
        }
        assert_eq!(read(&d).unwrap().px.to_pixels(), vec![[255, 128, 0, 255], [255, 0, 64, 191]]);
        // 10 bits a colour and 2 of alpha.
        let mut d = dx10(1, 1, 24);
        d.extend((1023u32 | 512 << 10 | 0 << 20 | 3 << 30).to_le_bytes());
        assert_eq!(read(&d).unwrap().px.to_pixels(), vec![[255, 128, 0, 255]]);
        // One exponent for three.
        let mut d = dx10(1, 1, 67);
        d.extend((256u32 | 128 << 9 | 0 << 18 | 16 << 27).to_le_bytes());
        assert_eq!(read(&d).unwrap().px.to_pixels(), vec![[255, 128, 0, 255]]);
        // Light with alpha in 4 bits each, which is grey.
        let mut d = head(1, 1, 0x20001, &[0; 4], 8, [0xf, 0, 0, 0xf0]);
        d.push(0x8f);
        assert_eq!(read(&d).unwrap().px.to_pixels(), vec![[255, 255, 255, 136]]);
        // DXT5 with the colours multiplied by alpha (DXT4): a block of one half see-through colour.
        let mut d = head(4, 4, 4, b"DXT4", 0, [0; 4]);
        d.extend([128, 128, 0, 0, 0, 0, 0, 0]);
        d.extend((0x4208u16).to_le_bytes()); // 66, 65, 66 as 5:6:5
        d.extend((0x4208u16).to_le_bytes());
        d.extend([0; 4]);
        let p = read(&d).unwrap().px.to_pixels()[0];
        assert_eq!(p[3], 128);
        assert!(p[0].abs_diff(131) <= 2, "{p:?}");
        // What it can't read says so.
        let d = dx10(4, 4, 999);
        assert!(read(&d).err().unwrap().contains("999"));
    }

    #[test]
    fn damaged_files() {
        let px = picture(37, 21);
        for i in [0, 13, 14, 19, 22, 29] {
            let d = write(37, 21, &px, &Options { mips: true, ..with(i) }, &Stop::default()).unwrap();
            for cut in [0, 4, 100, 127, 128, 140, 148, 200, d.len() / 2, d.len() - 1] {
                let _ = read(&d[..cut.min(d.len())]);
            }
            // Wrong sizes and formats.
            for (at, v) in [(12, 0u32), (16, 0), (12, 1 << 30), (16, u32::MAX), (28, u32::MAX), (88, 7), (88, 64), (92, u32::MAX), (112, 0x200), (112, 0xfe00 | 0x200), (128, 26), (136, 4), (140, u32::MAX)] {
                let mut d = d.clone();
                d[at..at + 4].copy_from_slice(&v.to_le_bytes());
                let _ = read(&d);
            }
        }
        // A picture larger than memory is turned away, not tried.
        let mut d = write(4, 4, &picture(4, 4), &with(19), &Stop::default()).unwrap();
        d[12..16].copy_from_slice(&(1u32 << 27).to_le_bytes());
        d[16..20].copy_from_slice(&(1u32 << 27).to_le_bytes());
        assert!(read(&d).is_err());
    }

    #[test]
    fn options_kept() {
        let o = Options { dds: 13, dds_dither: false, dds_speed: 2, uniform: true, cube: true, mips: true, mip_sampling: crate::transform::Sampling::Lanczos, mip_gamma: false, ..Options::of(Kind::Dds) };
        assert_eq!(Options::of_line(Kind::Dds, &o.to_line()), Some(o));
        // A line from before DDS.
        let old = "0 0 7 128 0 95 0 1 0 4 0 1";
        assert_eq!(Options::of_line(Kind::Png, old), Some(Options::of(Kind::Png)));
    }
}
