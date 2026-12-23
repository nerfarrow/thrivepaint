//! Opening and saving. Which kind a file is comes from its contents, not its name.

mod bc;
pub mod dds;
pub mod exif;
mod native;
mod write;

pub use crate::dither::Reduce;
use crate::{
    document::{Document, Layer},
    effect::Stop,
    ops, pdn,
    raster::Raster,
    transform::Sampling,
    Px,
};
use image::{ImageDecoder, ImageFormat};
use rayon::prelude::*;
use std::{borrow::Cow, io::Cursor, path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pdn,
    Png,
    Jpeg,
    Avif,
    Heic,
    JpegXl,
    JpegXr,
    WebP,
    Tiff,
    Bmp,
    Gif,
    Tga,
    Dds,
}

impl Kind {
    /// In the order they are offered.
    pub const ALL: [Kind; 13] = [Kind::Pdn, Kind::Avif, Kind::Bmp, Kind::Dds, Kind::Gif, Kind::Heic, Kind::Jpeg, Kind::JpegXl, Kind::JpegXr, Kind::Png, Kind::Tiff, Kind::Tga, Kind::WebP];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Pdn => "Paint.NET",
            Kind::Png => "PNG",
            Kind::Jpeg => "JPEG",
            Kind::Avif => "AVIF",
            Kind::Heic => "HEIC",
            Kind::JpegXl => "JPEG XL",
            Kind::JpegXr => "JPEG XR",
            Kind::WebP => "WebP",
            Kind::Tiff => "TIFF",
            Kind::Bmp => "BMP",
            Kind::Gif => "GIF",
            Kind::Tga => "TGA",
            Kind::Dds => "DirectDraw Surface (DDS)",
        }
    }

    /// How its files' names end, the usual one first.
    pub fn endings(self) -> &'static [&'static str] {
        match self {
            Kind::Pdn => &["pdn"],
            Kind::Png => &["png"],
            Kind::Jpeg => &["jpg", "jpeg", "jpe", "jfif", "exif"],
            Kind::Avif => &["avif"],
            Kind::Heic => &["heic", "heif", "hif"],
            Kind::JpegXl => &["jxl"],
            Kind::JpegXr => &["jxr", "wdp", "wmp", "hdp"],
            Kind::WebP => &["webp"],
            Kind::Tiff => &["tif", "tiff"],
            Kind::Bmp => &["bmp", "dib", "rle"],
            Kind::Gif => &["gif"],
            Kind::Tga => &["tga"],
            Kind::Dds => &["dds"],
        }
    }

    /// What a name's ending asks for.
    pub fn of_name(path: &Path) -> Option<Kind> {
        let end = path.extension()?.to_str()?.to_ascii_lowercase();
        Kind::ALL.into_iter().find(|k| k.endings().contains(&end.as_str()))
    }

    /// What the contents say it is.
    pub fn of_contents(d: &[u8]) -> Option<Kind> {
        Some(match d {
            [b'P', b'D', b'N', b'3', ..] | [0x1f, 0x8b, ..] => Kind::Pdn,
            [0x89, b'P', b'N', b'G', ..] => Kind::Png,
            [0xff, 0xd8, 0xff, ..] => Kind::Jpeg,
            [b'G', b'I', b'F', b'8', ..] => Kind::Gif,
            [b'B', b'M', ..] => Kind::Bmp,
            [b'D', b'D', b'S', b' ', ..] => Kind::Dds,
            [0xff, 0x0a, ..] | [0, 0, 0, 12, b'J', b'X', b'L', b' ', ..] => Kind::JpegXl,
            [b'I', b'I', 0xbc, 0x01, ..] => Kind::JpegXr,
            [b'I', b'I', 42 | 43, 0, ..] | [b'M', b'M', 0, 42 | 43, ..] => Kind::Tiff,
            _ if d.starts_with(b"RIFF") && d.get(8..12) == Some(b"WEBP") => Kind::WebP,
            _ if d.get(4..8) == Some(b"ftyp") => {
                // Which of the two it is stands in a list of names behind it.
                let n = u32::from_be_bytes(d[..4].try_into().expect("four")) as usize;
                let names = d.get(8..n.clamp(8, 256).min(d.len()))?;
                let has = |list: &[&[u8; 4]]| names.chunks_exact(4).enumerate().any(|(i, b)| i != 1 && list.iter().any(|l| **l == b));
                if has(&[b"avif", b"avis"]) {
                    Kind::Avif
                } else if has(&[b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1"]) {
                    Kind::Heic
                } else {
                    return None;
                }
            }
            _ if d.ends_with(b"TRUEVISION-XFILE.\0") => Kind::Tga,
            _ => return None,
        })
    }

    /// Keeps the layers apart.
    pub fn keeps_layers(self) -> bool {
        self == Kind::Pdn
    }

    /// The longest side there can be.
    pub fn most(self) -> u32 {
        match self {
            Kind::WebP => 16383,
            Kind::Jpeg => 65500,
            Kind::Gif | Kind::Tga => 65535,
            // As much as their libraries take.
            Kind::Avif | Kind::Heic => 32768,
            _ => u32::MAX,
        }
    }
}

// ---- how to save ----

/// How many bits a pixel gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// The fewest that lose nothing.
    Auto,
    B32,
    B24,
    B8,
    B4,
    B1,
}

impl Depth {
    pub fn label(self) -> &'static str {
        match self {
            Depth::Auto => "Auto-detect",
            Depth::B32 => "32-bit",
            Depth::B24 => "24-bit",
            Depth::B8 => "8-bit",
            Depth::B4 => "4-bit",
            Depth::B1 => "1-bit",
        }
    }

    /// With a list of colors.
    pub fn few(self) -> bool {
        matches!(self, Depth::B8 | Depth::B4 | Depth::B1)
    }
}

/// How finely the colors are kept, next to how bright the pixels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chroma {
    /// One for four pixels.
    Half,
    /// One for two side by side.
    Wide,
    Full,
}

impl Chroma {
    pub const ALL: [Chroma; 3] = [Chroma::Half, Chroma::Wide, Chroma::Full];

    pub fn label(self) -> &'static str {
        match self {
            Chroma::Half => "4:2:0 (Best Compression)",
            Chroma::Wide => "4:2:2",
            Chroma::Full => "4:4:4 (Best Quality)",
        }
    }
}

/// What can be set for a file. Every kind looks at some of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub depth: Depth,
    pub reduce: Reduce,
    /// 0 to 8: how much of what a pixel is off is handed on.
    pub dither: u32,
    /// What covers less than this is not there at all.
    pub threshold: u8,
    pub interlaced: bool,
    /// 1 to 100.
    pub quality: u8,
    pub lossless: bool,
    pub lossless_alpha: bool,
    pub chroma: Chroma,
    /// In the library's own numbers: WebP 0 to 6 and JPEG XL 1 to 9, more is slower; AVIF 0 to 9, more is faster.
    pub effort: u8,
    /// WebP: which of `PRESETS`.
    pub preset: u8,
    pub rle: bool,
    /// DDS: which of `dds::FORMATS`.
    pub dds: u8,
    /// DDS: what a pixel is off is handed on to the next (only some formats).
    pub dds_dither: bool,
    /// DDS: which of `dds::SPEEDS`, for BC6H and BC7.
    pub dds_speed: u8,
    /// DDS: every colour's errors count the same, not as much as the eye sees them.
    pub uniform: bool,
    /// DDS: a picture laid out as a cross is a cube's six faces.
    pub cube: bool,
    /// DDS: smaller copies, each half the one before.
    pub mips: bool,
    pub mip_sampling: Sampling,
    /// DDS: the copies are made smaller as light (gamma correction).
    pub mip_gamma: bool,
}

/// What a WebP file can be told it shows.
pub const PRESETS: [&str; 6] = ["Default", "Photo", "Picture", "Drawing", "Icon", "Text"];
/// How long an AVIF file may take, and the library's number for it.
pub const SPEEDS: [(&str, u8); 4] = [("Fast", 8), ("Medium", 6), ("Slow", 4), ("Very Slow", 2)];

impl Options {
    pub fn of(kind: Kind) -> Options {
        let o = Options {
            depth: Depth::Auto,
            reduce: Reduce::Octree,
            dither: 7,
            threshold: 128,
            interlaced: false,
            quality: 95,
            lossless: false,
            lossless_alpha: true,
            chroma: Chroma::Half,
            effort: 4,
            preset: 0,
            rle: true,
            dds: 0,
            dds_dither: true,
            dds_speed: 1,
            uniform: false,
            cube: false,
            mips: false,
            mip_sampling: Sampling::Bicubic,
            mip_gamma: true,
        };
        match kind {
            Kind::Jpeg => Options { chroma: Chroma::Wide, ..o },
            Kind::Avif => Options { quality: 85, effort: 6, ..o },
            Kind::Heic => Options { quality: 90, ..o },
            Kind::JpegXl => Options { quality: 90, effort: 7, ..o },
            Kind::JpegXr => Options { quality: 90, ..o },
            Kind::WebP => Options { quality: 95, effort: 4, ..o },
            _ => o,
        }
    }

    /// Whether there is anything to set.
    pub fn any(kind: Kind) -> bool {
        kind != Kind::Pdn
    }

    /// The depths to choose from.
    pub fn depths(kind: Kind) -> &'static [Depth] {
        match kind {
            Kind::Png | Kind::Bmp | Kind::Tiff => &[Depth::Auto, Depth::B32, Depth::B24, Depth::B8, Depth::B4, Depth::B1],
            Kind::Tga | Kind::JpegXr => &[Depth::Auto, Depth::B32, Depth::B24],
            _ => &[],
        }
    }

    /// Whether some pixels may have to take another color than their own.
    pub fn reduces(&self, kind: Kind) -> bool {
        kind == Kind::Gif || (self.depth.few() && Options::depths(kind).contains(&self.depth))
    }

    pub fn to_line(&self) -> String {
        let at = |x: Option<usize>| x.unwrap_or(0) as u32;
        [
            at(DEPTHS.iter().position(|d| *d == self.depth)),
            at(Reduce::ALL.iter().position(|r| *r == self.reduce)),
            self.dither,
            self.threshold as u32,
            self.interlaced as u32,
            self.quality as u32,
            self.lossless as u32,
            self.lossless_alpha as u32,
            at(Chroma::ALL.iter().position(|c| *c == self.chroma)),
            self.effort as u32,
            self.preset as u32,
            self.rle as u32,
            self.dds as u32,
            self.dds_dither as u32,
            self.dds_speed as u32,
            self.uniform as u32,
            self.cube as u32,
            self.mips as u32,
            at(Sampling::ALL.iter().position(|s| *s == self.mip_sampling)),
            self.mip_gamma as u32,
        ]
        .map(|n| n.to_string())
        .join(" ")
    }

    pub fn of_line(kind: Kind, s: &str) -> Option<Options> {
        let mut v: Vec<u32> = s.split(' ').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        // Lines from before DDS end after twelve.
        if v.len() == 12 {
            v.extend([0, 1, 1, 0, 0, 0, 1, 1]);
        }
        let [depth, reduce, dither, threshold, interlaced, quality, lossless, alpha, chroma, effort, preset, rle, dds, dds_dither, speed, uniform, cube, mips, sampling, gamma] = v[..] else { return None };
        Some(Options {
            depth: *DEPTHS.get(depth as usize).filter(|d| **d == Depth::Auto || Options::depths(kind).contains(d))?,
            reduce: *Reduce::ALL.get(reduce as usize)?,
            dither: dither.min(8),
            threshold: threshold.min(255) as u8,
            interlaced: interlaced != 0,
            quality: quality.clamp(1, 100) as u8,
            lossless: lossless != 0,
            lossless_alpha: alpha != 0,
            chroma: *Chroma::ALL.get(chroma as usize)?,
            effort: effort.min(9) as u8,
            preset: preset.min(PRESETS.len() as u32 - 1) as u8,
            rle: rle != 0,
            dds: dds.min(dds::FORMATS.len() as u32 - 1) as u8,
            dds_dither: dds_dither != 0,
            dds_speed: speed.min(dds::SPEEDS.len() as u32 - 1) as u8,
            uniform: uniform != 0,
            cube: cube != 0,
            mips: mips != 0,
            mip_sampling: *Sampling::ALL.get(sampling as usize)?,
            mip_gamma: gamma != 0,
        })
    }
}

const DEPTHS: [Depth; 6] = [Depth::Auto, Depth::B32, Depth::B24, Depth::B8, Depth::B4, Depth::B1];

// ---- opening ----

pub struct Opened {
    pub doc: Document,
    pub kind: Kind,
    /// How many pictures the file has. Only the first is opened.
    pub pages: u32,
}

pub fn open(path: &Path) -> Result<Opened, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    read_as(&data, Kind::of_name(path))
}

pub fn read(data: &[u8]) -> Result<Opened, String> {
    read_as(data, None)
}

/// What a PNG says in words keeps this before its name, so that it isn't taken for anything else.
pub(crate) const WORDS: &str = "$png.";

/// Whether a picture that size can be had. A damaged file can claim any size, and asking for memory
/// that isn't there would end the program: so this comes before anything is made.
/// For each pixel: once as it comes out of the file, once as the picture, once for showing it.
pub(crate) fn room(w: u64, h: u64) -> Result<(), String> {
    let most = memory() / 12;
    if w == 0 || h == 0 || w >= 1 << 28 || h >= 1 << 28 {
        return Err(format!("it says it is {w} by {h} pixels"));
    }
    if w * h > most {
        return Err(format!("it says it is {w} by {h} pixels, and there isn't enough memory for that"));
    }
    Ok(())
}

/// Bytes of memory that are free to use now.
pub(crate) fn memory() -> u64 {
    let s = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kib = s.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
    kib.map_or(1 << 33, |k| k * 1024)
}

/// What came out of a file, before it is a document.
struct Raw {
    px: Raster,
    parts: exif::Parts,
    words: exif::Notes,
    dpi: Option<f64>,
    pages: u32,
    /// Stands upright whatever the notes say.
    upright: bool,
}

fn read_as(data: &[u8], name: Option<Kind>) -> Result<Opened, String> {
    // Many TGA files have nothing to tell them by.
    let kind = Kind::of_contents(data).or(name.filter(|k| *k == Kind::Tga)).ok_or("thrivePaint doesn't know this kind of file")?;
    let raw = match kind {
        Kind::Pdn => return pdn::read(data).map(|doc| Opened { doc, kind, pages: 1 }),
        Kind::Png => read_png(data)?,
        Kind::Jpeg => Raw { dpi: jpeg_dpi(data), ..read_image(data, ImageFormat::Jpeg)? },
        Kind::Bmp => Raw { dpi: bmp_dpi(data), ..read_image(data, ImageFormat::Bmp)? },
        Kind::Gif => Raw { pages: gif_frames(data), ..read_image(data, ImageFormat::Gif)? },
        Kind::Tga => read_image(data, ImageFormat::Tga)?,
        Kind::Dds => dds::read(data)?,
        Kind::Avif | Kind::Heic | Kind::JpegXl | Kind::JpegXr | Kind::WebP | Kind::Tiff => {
            let f = native::read(kind, data)?;
            let mut parts = f.notes;
            let mut dpi = None;
            if kind == Kind::Tiff {
                // There the notes are the file's own.
                let tags = exif::read(data);
                let of = |id| tags.iter().find(|t| t.id == id).map(|t| t.data.clone()).unwrap_or_default();
                // Or, where it has no profile, the one it was read into (Display P3, for floats).
                let icc = Some(of(exif::ICC)).filter(|p| !p.is_empty()).unwrap_or(parts.icc);
                parts = exif::Parts { icc, xmp: of(exif::XMP), exif: exif::write(&tags) };
            }
            if kind == Kind::JpegXr {
                // Its notes are entries of a list, as a TIFF file's are; its own numbers begin with 0xBC.
                let mut d = data.to_vec();
                d[..4].copy_from_slice(b"II*\0");
                let all = exif::read(&d);
                let wide = all.iter().find(|t| t.id == 0xbc82 && t.kind == 11).and_then(|t| Some(f32::from_le_bytes(t.data.get(..4)?.try_into().ok()?) as f64));
                dpi = wide.filter(|d| (1.0..=100_000.0).contains(d));
                let tags: Vec<_> = all.into_iter().filter(|t| t.id >> 8 != 0xbc).collect();
                let of = |id| tags.iter().find(|t| t.id == id).map(|t| t.data.clone()).unwrap_or_default();
                parts = exif::Parts { icc: of(exif::ICC), xmp: of(exif::XMP), exif: exif::write(&tags) };
            }
            // These libraries have turned it already.
            let upright = matches!(kind, Kind::Avif | Kind::Heic | Kind::JpegXl | Kind::JpegXr);
            Raw { px: f.px, parts, words: vec![], dpi, pages: f.pages, upright }
        }
    };
    let tags = exif::read(&raw.parts.exif);
    let (w, h) = (raw.px.w, raw.px.h);
    let mut l = Layer::new("Background", raw.px);
    l.background = true;
    let mut doc = Document::of(w, h, vec![l]);
    // A photo from a phone held upright says so in a note; turn it the way it was meant.
    if !raw.upright {
        use ops::Turn::*;
        let turns: &[_] = match exif::turn(&tags) {
            2 => &[FlipAcross],
            3 => &[Half],
            4 => &[FlipDown],
            5 => &[Right, FlipAcross],
            6 => &[Right],
            7 => &[Right, FlipDown],
            8 => &[Left],
            _ => &[],
        };
        turns.iter().for_each(|t| ops::turn(&mut doc, *t));
    }
    doc.dpi = raw.dpi.or_else(|| exif::dpi(&tags)).unwrap_or(96.0);
    let mut notes = exif::notes(raw.parts);
    notes.extend(raw.words);
    doc.notes = Arc::new(notes);
    Ok(Opened { doc, kind, pages: raw.pages.max(1) })
}

fn read_image(data: &[u8], f: ImageFormat) -> Result<Raw, String> {
    let mut r = image::ImageReader::with_format(Cursor::new(data), f);
    // What it makes for itself on the way, such as a GIF's picture that is larger than its canvas.
    let mut most = image::Limits::no_limits();
    most.max_alloc = Some(memory() / 3);
    r.limits(most);
    let mut d = r.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = d.dimensions();
    room(w as u64, h as u64)?;
    let parts = exif::Parts {
        icc: d.icc_profile().ok().flatten().unwrap_or_default(),
        exif: d.exif_metadata().ok().flatten().unwrap_or_default(),
        xmp: d.xmp_metadata().ok().flatten().unwrap_or_default(),
    };
    let img = image::DynamicImage::from_decoder(d).map_err(|e| e.to_string())?.into_rgba8();
    let (w, h) = img.dimensions();
    let px: Vec<Px> = img.pixels().map(|p| p.0).collect();
    Ok(Raw { px: Raster::from_pixels(w, h, &px), parts, words: vec![], dpi: None, pages: 1, upright: false })
}

fn read_png(data: &[u8]) -> Result<Raw, String> {
    let wrong = |e: png::DecodingError| e.to_string();
    // It may take a lot: the files are the user's own, and large.
    let mut d = png::Decoder::new_with_limits(Cursor::new(data), png::Limits { bytes: 1 << 30 });
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut r = d.read_info().map_err(wrong)?;
    room(r.info().width as u64, r.info().height as u64)?;
    // Its colours by number (PNG's third edition), which come before a profile; and how bright it gets.
    let i = r.info();
    let coded = i.coding_independent_code_points.map(|c| crate::color::Coded { primaries: c.color_primaries, transfer: c.transfer_function });
    let cll = i.content_light_level.map_or(0, |c| c.max_content_light_level);
    let peak = if cll > 0 { cll } else { i.mastering_display_color_volume.map_or(0, |m| m.max_luminance) } as f64 / 10000.0;
    let mut buf = vec![0; r.output_buffer_size().ok_or("there is not enough memory for it")?];
    let f = r.next_frame(&mut buf).map_err(wrong)?;
    let (w, h) = (f.width, f.height);
    // Twice as fine as it is here, the numbers are rounded.
    let one = |v: &[u8]| if v.len() == 2 { ((u16::from_be_bytes([v[0], v[1]]) as u32 * 255 + 32767) / 65535) as u8 } else { v[0] };
    let deep = if f.bit_depth == png::BitDepth::Sixteen { 2 } else { 1 };
    let each = f.color_type.samples() * deep;
    let px = if let Some(c) = coded.filter(|c| c.hdr()) {
        // Brighter than a screen usually is: brought down from all its steps.
        let wide = |v: &[u8]| if v.len() == 2 { u16::from_be_bytes([v[0], v[1]]) } else { v[0] as u16 * 257 };
        let mut px = vec![[0u16; 4]; w as usize * h as usize];
        px.par_chunks_mut(w as usize).zip(buf.par_chunks(f.line_size)).for_each(|(to, from)| {
            for (to, p) in to.iter_mut().zip(from.chunks_exact(each)) {
                let at = |i: usize| wide(&p[i * deep..(i + 1) * deep]);
                *to = if each == 2 * deep { [at(0), at(0), at(0), at(1)] } else { [at(0), at(1), at(2), at(3)] };
            }
        });
        drop(buf);
        crate::color::tone_map(w, h, &px, c, peak)
    } else {
        let mut px = vec![[0u8; 4]; w as usize * h as usize];
        px.par_chunks_mut(w as usize).zip(buf.par_chunks(f.line_size)).for_each(|(to, from)| {
            for (to, p) in to.iter_mut().zip(from.chunks_exact(each)) {
                let at = |i: usize| one(&p[i * deep..(i + 1) * deep]);
                *to = if each == 2 * deep { [at(0), at(0), at(0), at(1)] } else { [at(0), at(1), at(2), at(3)] };
            }
        });
        drop(buf);
        Raster::from_pixels(w, h, &px)
    };
    // What stands behind the picture. If that is damaged, the picture is there all the same.
    let _ = r.finish();
    let i = r.info();
    let icc = i.icc_profile.as_deref().unwrap_or_default().to_vec();
    let icc = match coded {
        Some(c) if c.hdr() => crate::color::Known::P3.icc().to_vec(),
        // Numbers it can't be told by leave the profile to say it.
        Some(c) => c.profile().or_else(|| matches!(c.primaries, 1 | 2).then(Vec::new)).unwrap_or(icc),
        None => icc,
    };
    let mut parts = exif::Parts { icc, exif: i.exif_metadata.as_deref().unwrap_or_default().to_vec(), xmp: vec![] };
    let mut words = vec![];
    let all = i.uncompressed_latin1_text.iter().map(|t| (&t.keyword, Some(t.text.clone())));
    let all = all.chain(i.compressed_latin1_text.iter().map(|t| (&t.keyword, t.get_text().ok())));
    let all = all.chain(i.utf8_text.iter().map(|t| (&t.keyword, t.get_text().ok())));
    for (k, v) in all {
        match v {
            Some(v) if k == write::XMP_WORD => parts.xmp = v.into_bytes(),
            // Some programs put a camera's notes there as text, and what else it is can't be told.
            Some(v) if !k.starts_with("Raw profile type") => words.push((format!("{WORDS}{k}"), v)),
            _ => {}
        }
    }
    let dpi = i.pixel_dims.filter(|d| d.unit == png::Unit::Meter && d.xppu > 0).map(|d| meter(d.xppu));
    let pages = i.animation_control.map_or(1, |a| a.num_frames);
    Ok(Raw { px, parts, words, dpi, pages, upright: false })
}

/// Dots per inch, from so many in a meter.
fn meter(n: u32) -> f64 {
    (n as f64 * 0.0254 * 100.0).round() / 100.0
}

fn gif_frames(data: &[u8]) -> u32 {
    let mut o = gif::DecodeOptions::new();
    o.skip_frame_decoding(true);
    let Ok(mut d) = o.read_info(data) else { return 1 };
    let mut n = 0;
    while let Ok(Some(_)) = d.next_frame_info() {
        n += 1;
    }
    n
}

fn bmp_dpi(data: &[u8]) -> Option<f64> {
    let n = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four")));
    n(38).filter(|m| n(14) >= Some(40) && (40..4_000_000).contains(m)).map(meter)
}

fn jpeg_dpi(data: &[u8]) -> Option<f64> {
    let at = data.windows(5).take(64).position(|w| w == b"JFIF\0")?;
    let d = data.get(at + 7..at + 10)?;
    let n = u16::from_be_bytes([d[1], d[2]]) as f64;
    match (d[0], n) {
        (_, 0.0) => None,
        (1, n) => Some(n),
        (2, n) => Some(n * 2.54),
        _ => None,
    }
}

// ---- saving ----

/// A document as the files have it that don't keep layers. To be made once and encoded often,
/// while somebody is trying out what to set.
pub struct Flat {
    pub w: u32,
    pub h: u32,
    px: Vec<Px>,
    dpi: f64,
    notes: Arc<exif::Notes>,
}

impl Flat {
    pub fn of(doc: &Document) -> Flat {
        Flat { w: doc.w, h: doc.h, px: doc.flat().to_pixels(), dpi: doc.dpi, notes: doc.notes.clone() }
    }

    pub fn encode(&self, kind: Kind, o: &Options, stop: &Stop) -> Result<Vec<u8>, String> {
        let (w, h) = (self.w, self.h);
        if w.max(h) > kind.most() {
            return Err(format!("{} files can be {} pixels wide and high at most, and this picture is {w} × {h}", kind.label(), kind.most()));
        }
        let tags = exif::tags(&self.notes, self.dpi, (w, h));
        // Where nothing in the file can be see-through, white shows.
        let solid = match kind {
            Kind::Jpeg => true,
            Kind::Png => o.depth == Depth::B24,
            Kind::Bmp | Kind::Tiff | Kind::Tga => !matches!(o.depth, Depth::Auto | Depth::B32),
            Kind::JpegXr => o.depth == Depth::B24,
            _ => false,
        };
        let px = if solid { Cow::Owned(write::on_white(&self.px)) } else { Cow::Borrowed(&self.px[..]) };
        let px = &px[..];
        match kind {
            Kind::Pdn => unreachable!("that one keeps its layers"),
            Kind::Png => write::png(w, h, px, o, Some(self.dpi), &tags, &self.notes, stop),
            Kind::Bmp => write::bmp(w, h, px, o, self.dpi, stop),
            Kind::Gif => write::gif(w, h, px, o, stop),
            Kind::Tiff => write::tiff(w, h, px, o, &tags, stop),
            Kind::Tga => write::tga(w, h, px, o),
            Kind::Dds => dds::write(w, h, px, o, stop),
            Kind::Jpeg | Kind::Avif | Kind::Heic | Kind::JpegXl | Kind::JpegXr | Kind::WebP => {
                let mut notes = exif::parts(&tags);
                // These have no place of their own for the print size.
                if kind != Kind::Jpeg && notes.exif.is_empty() && self.dpi != 96.0 {
                    notes.exif = exif::write(&tags);
                }
                native::write(kind, &native::Picture { w, h, px, dpi: self.dpi, notes: &notes }, o, stop)
            }
        }
    }
}

/// The file's bytes.
pub fn encode(doc: &Document, kind: Kind, o: &Options) -> Result<Vec<u8>, String> {
    if kind == Kind::Pdn {
        return Ok(pdn::write(doc));
    }
    Flat::of(doc).encode(kind, o, &Stop::default())
}

pub fn save(doc: &Document, path: &Path, kind: Kind, o: &Options) -> Result<(), String> {
    put(path, &encode(doc, kind, o)?)
}

/// Written beside the old file and then put in its place, so that a full disk or a crash
/// halfway never costs the picture that was there.
pub fn put(path: &Path, data: &[u8]) -> Result<(), String> {
    // Follow a link to the real file, or the link itself would be replaced.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let name = path.file_name().ok_or("no file name")?.to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.thrivepaint-{}", std::process::id()));
    let put = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if let Ok(old) = std::fs::metadata(&path) {
            let _ = std::fs::set_permissions(&tmp, old.permissions());
        }
        std::fs::rename(&tmp, &path)
    };
    put().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// As small as it gets without losing anything, and with nothing said.
pub fn png_bytes(w: u32, h: u32, px: &[Px], dpi: Option<f64>) -> Vec<u8> {
    write::png(w, h, px, &Options::of(Kind::Png), dpi, &[], &[], &Stop::default()).expect("writing to memory")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::BlendMode;
    use crate::geom::Rect;

    fn doc() -> Document {
        // Wider than one piece of a .pdn, with every mode, odd names, and see-through parts.
        let (w, h) = (333u32, 257u32);
        let layers = BlendMode::ALL
            .into_iter()
            .enumerate()
            .map(|(i, mode)| {
                let px: Vec<Px> = (0..w * h).map(|n| [n as u8, (n >> 8) as u8, i as u8 * 9, if n % 7 == 0 { 0 } else { (n / 3) as u8 }]).collect();
                let mut l = Layer::new(format!("Läyer 层 {i}"), Raster::from_pixels(w, h, &px));
                (l.mode, l.opacity, l.visible, l.background) = (mode, 255 - i as u8, i % 3 != 1, i == 0);
                l
            })
            .collect();
        let mut d = Document::of(w, h, layers);
        d.dpi = 300.0;
        d
    }

    /// A pixel's colour doesn't matter where nothing shows.
    fn seen(r: &Raster) -> Vec<Px> {
        r.to_pixels().into_iter().map(|p| if p[3] == 0 { [0; 4] } else { p }).collect()
    }

    /// What a file gives back, read by what it is and nothing else.
    fn back(d: &Document, kind: Kind, o: &Options) -> Document {
        let b = read(&encode(d, kind, o).unwrap_or_else(|e| panic!("{kind:?}: {e}"))).unwrap_or_else(|e| panic!("{kind:?} {o:?}: {e}"));
        assert_eq!((b.kind, b.doc.w, b.doc.h, b.pages), (kind, d.w, d.h, 1));
        b.doc
    }

    fn usual(kind: Kind) -> Options {
        Options::of(kind)
    }

    /// A photo of sorts: soft colors, no two pixels the same.
    fn photo(w: u32, h: u32, clear: bool) -> Document {
        let px: Vec<Px> = (0..h)
            .flat_map(|y| (0..w).map(move |x| [(x * 255 / w) as u8, (y * 255 / h) as u8, ((x + y) * 127 / (w + h)) as u8 + 60, if clear { 255 - (x * 255 / w) as u8 } else { 255 }]))
            .collect();
        Document::of(w, h, vec![Layer::new("", Raster::from_pixels(w, h, &px))])
    }

    /// The most any channel is off, where something shows.
    fn off(a: &Document, b: &Document) -> u8 {
        let (a, b) = (a.flat().to_pixels(), b.flat().to_pixels());
        a.iter().zip(&b).filter(|(a, _)| a[3] > 16).flat_map(|(a, b)| (0..4).map(|k| a[k].abs_diff(b[k]))).max().unwrap_or(0)
    }

    #[test]
    fn pdn_there_and_back() {
        let d = doc();
        let b = back(&d, Kind::Pdn, &usual(Kind::Pdn));
        assert_eq!((b.dpi, b.layers.len()), (300.0, 14));
        for (a, b) in d.layers.iter().zip(&b.layers) {
            assert_eq!((&a.name, a.mode, a.opacity, a.visible, a.background), (&b.name, b.mode, b.opacity, b.visible, b.background));
            assert_eq!(seen(&a.px), seen(&b.px));
        }
    }

    #[test]
    fn nothing_is_lost() {
        let d = doc();
        let mut still = photo(201, 77, false);
        still.dpi = 300.0;
        for kind in [Kind::Png, Kind::Tiff, Kind::Tga, Kind::Bmp, Kind::WebP, Kind::JpegXl, Kind::JpegXr, Kind::Avif, Kind::Heic] {
            // A JPEG XR is lossless at 100.
            let o = Options { lossless: true, quality: if kind == Kind::JpegXr { 100 } else { usual(kind).quality }, ..usual(kind) };
            let says = |b: &Document| if kind == Kind::Tga { b.dpi == 96.0 } else { (b.dpi - 300.0).abs() < 0.01 };
            let b = back(&still, kind, &o);
            assert!(says(&b) && b.flat().to_pixels() == still.flat().to_pixels(), "{kind:?} {} {}", b.dpi, off(&still, &b));
            // Nothing in between that shows through, which HEIC's library can't do without loss.
            if kind != Kind::Heic {
                let b = back(&d, kind, &o);
                assert!(says(&b) && seen(&b.flat()) == seen(&d.flat()), "{kind:?} {} {}", b.dpi, off(&d, &b));
            }
        }
        // The same where the rows are sent in seven goes.
        for o in [Options { interlaced: true, ..usual(Kind::Png) }, Options { interlaced: true, depth: Depth::B32, ..usual(Kind::Png) }] {
            assert!(seen(&back(&d, Kind::Png, &o).flat()) == seen(&d.flat()));
            for (w, h) in [(1, 1), (2, 3), (5, 1), (1, 9), (9, 9)] {
                let d = photo(w, h, true);
                assert!(seen(&back(&d, Kind::Png, &o).flat()) == seen(&d.flat()), "{w} {h}");
            }
        }
    }

    #[test]
    fn a_little_is_lost() {
        for kind in [Kind::Jpeg, Kind::WebP, Kind::JpegXl, Kind::JpegXr, Kind::Avif, Kind::Heic] {
            let mut solid = photo(200, 150, false);
            solid.dpi = 150.0;
            let sizes = [20, 95].map(|quality| {
                let o = Options { quality, ..usual(kind) };
                let b = back(&solid, kind, &o);
                assert!(b.dpi == 150.0 && off(&solid, &b) < if quality == 20 { 48 } else { 16 }, "{kind:?} {quality} {} {}", b.dpi, off(&solid, &b));
                encode(&solid, kind, &o).unwrap().len()
            });
            assert!(sizes[0] < sizes[1], "{kind:?} {sizes:?}");
            if kind != Kind::Jpeg {
                let clear = photo(200, 150, true);
                let b = back(&clear, kind, &usual(kind));
                assert!(off(&clear, &b) < 24, "{kind:?} {}", off(&clear, &b));
            }
        }
        // White shows where nothing is.
        let mut d = Document::new(64, 48, [200, 60, 30, 255]);
        d.layer_mut().px.edit(Rect::new(0, 0, 16, 16), |_, _, r| r.fill([0; 4]));
        for (kind, depth) in [(Kind::Jpeg, Depth::Auto), (Kind::Png, Depth::B24), (Kind::Bmp, Depth::B24), (Kind::Tiff, Depth::B24), (Kind::Tga, Depth::B24), (Kind::JpegXr, Depth::B24)] {
            let b = back(&d, kind, &Options { depth, ..usual(kind) });
            let (p, c) = (b.layers[0].px.get(40, 30), b.layers[0].px.get(2, 2));
            assert!(p[0].abs_diff(200) < 4 && p[1].abs_diff(60) < 4 && c[2] > 250 && c[3] == 255, "{kind:?} {p:?} {c:?}");
        }
    }

    /// JPEG XR: written as Paint.NET writes it, and every kind of pixel the library has read.
    #[test]
    fn jpeg_xr() {
        // What the picture in a file was made rougher by, and how much its blocks overlap: brightness
        // coarsest (and middle) and finest, colour coarsest, middle and finest.
        let made = |f: &[u8]| -> (u8, [u8; 5]) {
            let n32 = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as usize;
            let list = n32(4);
            let n = u16::from_le_bytes([f[list], f[list + 1]]) as usize;
            let at = |tag: u16| (0..n).map(|i| list + 2 + 12 * i).find(|&e| u16::from_le_bytes([f[e], f[e + 1]]) == tag).map(|e| n32(e + 8)).unwrap();
            // The alpha picture's length, which the library gets wrong.
            if (0..n).any(|i| u16::from_le_bytes([f[list + 2 + 12 * i], f[list + 3 + 12 * i]]) == 0xbcc2) {
                assert_eq!(at(0xbcc2) + at(0xbcc3), f.len());
            }
            let o = at(0xbcc0);
            let bits: Vec<u8> = f[o + 16..o + 32].iter().flat_map(|b| (0..8).rev().map(move |k| b >> k & 1)).collect();
            let get = |from: usize| bits[from..from + 8].iter().fold(0, |v, b| v * 2 + b);
            let (dc, lp, hp) = (19, 47, 75);
            (f[o + 9] & 3, [get(dc), get(hp), get(dc + 8), get(lp + 8), get(hp + 8)])
        };
        let clear = photo(200, 150, true);
        for (quality, want) in [(90, (0, [16, 24, 27, 36, 42])), (50, (1, [44, 53, 55, 65, 70])), (10, (2, [64, 72, 75, 84, 90]))] {
            assert_eq!(made(&encode(&clear, Kind::JpegXr, &Options { quality, ..usual(Kind::JpegXr) }).unwrap()), want, "{quality}");
        }
        // 24 bits where nothing shows through, and 32 where something does.
        let solid = photo(64, 48, false);
        let bytes = |d: &Document, depth| encode(d, Kind::JpegXr, &Options { depth, ..usual(Kind::JpegXr) }).unwrap();
        // The last byte of the kind of pixel: 0x0c is 24 bits (BGR), 0x0f 32 (BGRA).
        let guid = |f: Vec<u8>| {
            let list = u32::from_le_bytes(f[4..8].try_into().unwrap()) as usize;
            let n = u16::from_le_bytes([f[list], f[list + 1]]) as usize;
            let e = (0..n).map(|i| list + 2 + 12 * i).find(|&e| f[e] == 0x01 && f[e + 1] == 0xbc).unwrap();
            f[u32::from_le_bytes(f[e + 8..e + 12].try_into().unwrap()) as usize + 15]
        };
        assert_eq!([guid(bytes(&solid, Depth::Auto)), guid(bytes(&clear, Depth::Auto)), guid(bytes(&clear, Depth::B24)), guid(bytes(&solid, Depth::B32))], [0x0c, 0x0f, 0x0c, 0x0f]);

        // The kinds of pixel other programs write, from the same colours.
        let (w, h) = (40u32, 24u32);
        let want: Vec<Px> = (0..w * h).map(|i| [(i % w * 6) as u8, (i / w * 10) as u8, ((i % w * 3 + i / w * 5) % 256) as u8, [255, 128, 40, 0][(i / w / 6) as usize]]).collect();
        let lin = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let each = |f: &dyn Fn(&Px) -> Vec<u8>| -> Vec<u8> { want.iter().flat_map(f).collect() };
        let rgbe = |p: &Px| {
            let l = [lin(p[0]), lin(p[1]), lin(p[2])];
            let most = l.iter().cloned().fold(0.0, f64::max);
            if most < 1e-30 {
                return vec![0; 4];
            }
            let e = most.log2().floor() as i32 + 1;
            let k = 256.0 / 2f64.powi(e);
            vec![(l[0] * k) as u8, (l[1] * k) as u8, (l[2] * k) as u8, (e + 128) as u8]
        };
        let bw: Vec<u8> = (0..h).flat_map(|y| (0..w.div_ceil(8)).map(move |b| (0..8).fold(0u8, |v, k| v << 1 | (b * 8 + k < w && (y * w + b * 8 + k) % w * 6 >= 128) as u8))).collect();
        let kinds: [(&str, Vec<u8>, usize, u8); 10] = [
            ("24bppRGB", each(&|p| vec![p[0], p[1], p[2]]), 3, 0),
            ("32bppPBGRA", each(&|p| [2, 1, 0].map(|k| (p[k] as u32 * p[3] as u32 + 127) / 255).map(|v| v as u8).into_iter().chain([p[3]]).collect()), 4, 2),
            ("48bppRGB", each(&|p| p[..3].iter().flat_map(|v| (*v as u16 * 257).to_le_bytes()).collect()), 6, 0),
            ("64bppRGBAHalf", each(&|p| [lin(p[0]), lin(p[1]), lin(p[2]), p[3] as f64 / 255.0].iter().flat_map(|v| bc::half(*v as f32).to_le_bytes()).collect()), 8, 1),
            ("8bppGray", each(&|p| vec![p[0]]), 1, 0),
            ("BlackWhite", bw, 0, 0),
            ("16bppRGB565", each(&|p| ((p[0] as u16 >> 3) << 11 | (p[1] as u16 >> 2) << 5 | p[2] as u16 >> 3).to_le_bytes().to_vec()), 2, 0),
            ("128bppRGBAFloat", each(&|p| [lin(p[0]), lin(p[1]), lin(p[2]), p[3] as f64 / 255.0].iter().flat_map(|v| (*v as f32).to_le_bytes()).collect()), 16, 2),
            ("32bppRGBE", each(&rgbe), 4, 2),
            ("64bppRGBFixedPoint", each(&|p| [lin(p[0]), lin(p[1]), lin(p[2]), 0.0].iter().flat_map(|v| ((v * 8192.0).round() as i16).to_le_bytes()).collect()), 8, 1),
        ];
        for (i, (name, px, size, most)) in kinds.into_iter().enumerate() {
            let stride = if size == 0 { w.div_ceil(8) as usize } else { w as usize * size };
            let f = native::jxr_as(i as i32, w, h, &px, stride).unwrap_or_else(|e| panic!("{name}: {e}"));
            let b = read(&f).unwrap_or_else(|e| panic!("{name}: {e}")).doc.flat().to_pixels();
            let alpha = matches!(i, 1 | 3 | 7);
            // Light in numbers is brought down as an HDR picture is (`color::scrgb` holds that to Paint.NET).
            let light: Vec<[f32; 4]> = want.iter().map(|p| [lin(p[0]) as f32, lin(p[1]) as f32, lin(p[2]) as f32, if alpha { p[3] as f32 / 255.0 } else { 1.0 }]).collect();
            let shown = if matches!(i, 3 | 7 | 9) { crate::color::scrgb(w, h, &light).to_pixels() } else { vec![] };
            for (k, (g, p)) in b.iter().zip(&want).enumerate() {
                let p: Px = match i {
                    4 => [p[0], p[0], p[0], 255],
                    5 => [if p[0] >= 128 { 255 } else { 0 }; 3].into_iter().chain([255]).collect::<Vec<_>>().try_into().unwrap(),
                    6 => [((p[0] >> 3) as u32 * 255 + 15) / 31, ((p[1] >> 2) as u32 * 255 + 31) / 63, ((p[2] >> 3) as u32 * 255 + 15) / 31, 255].map(|v| v as u8),
                    3 | 7 | 9 => shown[k],
                    // One exponent for all three leaves little of a dark one beside a bright one: what the file
                    // holds, clipped at white and in Display P3.
                    8 => {
                        let e = rgbe(p);
                        let light = |m: u8| (m as f64 * 2f64.powi(e[3] as i32 - 136)).min(1.0);
                        let srgb = |v: f64| ((if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8;
                        let p3 = [[0.8224621, 0.1775380, 0.0], [0.0331941, 0.9668058, 0.0], [0.0170827, 0.0723974, 0.9105199]];
                        let l = [0, 1, 2].map(|c| if e[3] == 0 { 0.0 } else { light(e[c]) });
                        let [r, g, b] = p3.map(|m| srgb(m[0] * l[0] + m[1] * l[1] + m[2] * l[2]));
                        [r, g, b, 255]
                    }
                    _ if alpha => *p,
                    _ => [p[0], p[1], p[2], 255],
                };
                // Where hardly anything shows, a colour weakened by it has little left of itself.
                let near = if p[3] < 64 { 255 } else { most + (p[3] < 255 && i == 1) as u8 * 2 };
                assert!(g[3].abs_diff(p[3]) <= most && (0..3).all(|c| g[c].abs_diff(p[c]) <= near), "{name} at {k}: {g:?} for {p:?}");
            }
        }
        // Printing colours are not for a screen.
        let e = native::jxr_as(10, w, h, &vec![0; (w * h * 4) as usize], w as usize * 4).and_then(|f| read(&f).map(|_| ()));
        assert!(e.is_err_and(|e| e.contains("CMYK")));
    }

    #[test]
    fn with_few_colors() {
        let d = photo(150, 90, true);
        for kind in [Kind::Png, Kind::Bmp, Kind::Tiff, Kind::Gif] {
            for (depth, most) in [(Depth::B8, 256), (Depth::B4, 16), (Depth::B1, 2)] {
                for reduce in Reduce::ALL {
                    for dither in [0, 7] {
                        let b = back(&d, kind, &Options { depth, reduce, dither, ..usual(kind) });
                        let mut v = b.flat().to_pixels();
                        v.sort();
                        v.dedup();
                        let most = if kind == Kind::Gif { 256 } else { most };
                        assert!(v.len() <= most && v.len() > 1, "{kind:?} {depth:?}: {}", v.len());
                        let gone = b.flat().get(149, 5)[3];
                        assert_eq!(gone, if matches!(kind, Kind::Png | Kind::Gif) { 0 } else { 255 }, "{kind:?}");
                    }
                }
            }
        }
        // Few enough as it is: all of them stay, see-through ones too, and the file is small.
        let px: Vec<Px> = (0..64 * 64u32).map(|i| [(i % 13) as u8 * 19, 7, 200, [0, 100, 255][(i / 64 % 3) as usize]]).collect();
        let d = Document::of(64, 64, vec![Layer::new("", Raster::from_pixels(64, 64, &px))]);
        let small = encode(&d, Kind::Png, &usual(Kind::Png)).unwrap();
        let large = encode(&d, Kind::Png, &Options { depth: Depth::B32, ..usual(Kind::Png) }).unwrap();
        assert!(small[25] == 3 && small.len() < large.len() && seen(&read(&small).unwrap().doc.flat()) == seen(&d.flat()));
        assert_eq!(large[25], 6);
    }

    #[test]
    fn what_a_file_says_stays() {
        let t = |id, kind, data: &[u8]| exif::Tag { id, kind, data: data.to_vec() };
        let said = [
            t(1, 2, b"N\0"),
            t(2, 5, &[35, 0, 0, 0, 1, 0, 0, 0, 28, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0]),
            t(271, 2, b"Motorola\0"),
            t(700, 1, b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><a>Rating 5</a></x:xmpmeta>"),
            t(33434, 5, &[1, 0, 0, 0, 250, 0, 0, 0]),
            t(34675, 7, &profile()),
        ];
        let mut d = photo(120, 80, false);
        d.dpi = 240.0;
        d.notes = Arc::new(said.iter().enumerate().map(|(i, t)| exif::note(i, t)).collect());
        for kind in [Kind::Pdn, Kind::Png, Kind::Jpeg, Kind::Tiff, Kind::WebP, Kind::JpegXl, Kind::JpegXr, Kind::Avif, Kind::Heic] {
            // With loss JPEG XL brings the colors to a space of its own, and says which.
            let b = back(&d, kind, &Options { lossless: kind == Kind::JpegXl, ..usual(kind) });
            let mut now: Vec<_> = b.notes.iter().filter_map(|(k, v)| exif::tag(k, v)).filter(|t| ![282, 283, 296].contains(&t.id)).collect();
            now.sort_by_key(|t| t.id);
            assert_eq!(now, said, "{kind:?}");
            assert_eq!(b.dpi, 240.0, "{kind:?}");
        }
        // A PNG's words come back in a PNG, and don't get into a .pdn.
        let words = vec![("$png.Title".to_owned(), "Käse 層".to_owned()), ("$png.Author".to_owned(), "nobody".to_owned())];
        d.notes = Arc::new(words.clone());
        let mut b = back(&d, Kind::Png, &usual(Kind::Png)).notes.to_vec();
        b.sort();
        let mut words = words;
        words.sort();
        assert_eq!(b, words);
        assert!(back(&d, Kind::Pdn, &usual(Kind::Pdn)).notes.iter().all(|n| !n.0.starts_with("$png")));
    }

    /// A profile as small as they get: where its red, green and blue lie (those of Adobe RGB), and a gamma.
    fn profile() -> Vec<u8> {
        let xyz = |v: [f64; 3]| -> Vec<u8> { b"XYZ \0\0\0\0".iter().copied().chain(v.iter().flat_map(|n| ((n * 65536.0).round() as i32).to_be_bytes())).collect() };
        let text = |s: &str| -> Vec<u8> {
            let wide: Vec<u8> = s.encode_utf16().flat_map(|c| c.to_be_bytes()).collect();
            [b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0cenUS".to_vec(), (wide.len() as u32).to_be_bytes().to_vec(), 28u32.to_be_bytes().to_vec(), wide].concat()
        };
        let curve = [b"curv\0\0\0\0\0\0\0\x01".to_vec(), 0x0233u16.to_be_bytes().to_vec()].concat();
        let parts = [
            (b"desc", text("test")),
            (b"cprt", text("none")),
            (b"wtpt", xyz([0.9642, 1.0, 0.8249])),
            (b"rXYZ", xyz([0.60974, 0.31111, 0.01947])),
            (b"gXYZ", xyz([0.20528, 0.62567, 0.06087])),
            (b"bXYZ", xyz([0.14919, 0.06322, 0.74457])),
            (b"rTRC", curve.clone()),
            (b"gTRC", curve.clone()),
            (b"bTRC", curve),
        ];
        let mut p = vec![0u8; 128];
        p[8..12].copy_from_slice(&[4, 0x30, 0, 0]);
        p[12..24].copy_from_slice(b"mntrRGB XYZ ");
        p[24..36].copy_from_slice(&[7, 234, 0, 12, 0, 19, 0, 0, 0, 0, 0, 0]);
        p[36..40].copy_from_slice(b"acsp");
        p[68..80].copy_from_slice(&xyz([0.9642, 1.0, 0.8249])[8..]);
        p.extend((parts.len() as u32).to_be_bytes());
        let mut body: Vec<u8> = vec![];
        let start = 132 + 12 * parts.len();
        for (name, mut v) in parts {
            p.extend(name);
            p.extend(((start + body.len()) as u32).to_be_bytes());
            p.extend((v.len() as u32).to_be_bytes());
            v.resize(v.len().next_multiple_of(4), 0);
            body.extend(v);
        }
        p.extend(body);
        let n = (p.len() as u32).to_be_bytes();
        p[..4].copy_from_slice(&n);
        p
    }

    /// Held upright, the phone's note says how to turn it; all eight ways end up the same.
    #[test]
    fn turned_upright() {
        let (w, h) = (24u32, 16u32);
        let up = |x: u32, y: u32| if y < h / 2 { if x < w / 2 { [250, 0, 0, 255] } else { [0, 250, 0, 255] } } else if x < w / 2 { [0, 0, 250, 255] } else { [250, 250, 0, 255] };
        for t in 1..=8u16 {
            // How it lies in the file.
            let (fw, fh) = if t < 5 { (w, h) } else { (h, w) };
            let px: Vec<Px> = (0..fh)
                .flat_map(|y| (0..fw).map(move |x| (x, y)))
                .map(|(x, y)| match t {
                    1 => up(x, y),
                    2 => up(w - 1 - x, y),
                    3 => up(w - 1 - x, h - 1 - y),
                    4 => up(x, h - 1 - y),
                    5 => up(y, x),
                    6 => up(w - 1 - y, x),
                    7 => up(w - 1 - y, h - 1 - x),
                    _ => up(y, h - 1 - x),
                })
                .collect();
            let tags = vec![exif::Tag { id: 274, kind: 3, data: vec![t as u8, 0] }];
            for kind in [Kind::Png, Kind::WebP, Kind::Jpeg] {
                let p = exif::Parts { exif: exif::write(&tags), ..Default::default() };
                let o = Options { lossless: true, chroma: Chroma::Full, ..usual(kind) };
                let stop = Stop::default();
                let file = if kind == Kind::Png { write::png(fw, fh, &px, &o, None, &tags, &[], &stop) } else { native::write(kind, &native::Picture { w: fw, h: fh, px: &px, dpi: 96.0, notes: &p }, &o, &stop) };
                let b = read(&file.unwrap()).unwrap().doc;
                let seen = [(3, 3), (20, 3), (3, 12), (20, 12)].map(|(x, y)| b.layers[0].px.get(x, y));
                let want = [(3, 3), (20, 3), (3, 12), (20, 12)].map(|(x, y)| up(x, y));
                assert!((b.w, b.h) == (w, h) && seen.iter().zip(want).all(|(a, b)| (0..3).all(|k| a[k].abs_diff(b[k]) < 12)), "{kind:?} {t}: {seen:?}");
                assert!(b.notes.is_empty());
            }
        }
    }

    /// A TIFF of floats or 32-bit numbers, written out by hand: `form` 3 is floats, 1 whole numbers.
    fn wide_tiff(bits: u16, form: u16, n: u16, extra: Option<u16>, planar: bool, tile: Option<u32>, at: impl Fn(u32, u32, usize) -> f64) -> Vec<u8> {
        let (w, h) = (40u32, 20u32);
        let one = |v: f64| -> Vec<u8> {
            match (form, bits) {
                (3, 32) => (v as f32).to_le_bytes().to_vec(),
                (3, _) => half::f16_bits(v as f32).to_le_bytes().to_vec(),
                _ => ((v.clamp(0.0, 1.0) * u32::MAX as f64).round() as u32).to_le_bytes().to_vec(),
            }
        };
        // The pieces: strips (one a plane) or tiles, each plane's after the other's.
        let (pw, ph) = tile.map_or((w, h), |t| (t, t));
        let mut pieces = vec![];
        for k in 0..if planar { n } else { 1 } {
            for ty in (0..h).step_by(ph as usize) {
                for tx in (0..w).step_by(pw as usize) {
                    let mut b = vec![];
                    for y in ty..ty + ph {
                        for x in tx..tx + pw {
                            for c in if planar { k..k + 1 } else { 0..n } {
                                b.extend(one(if x < w && y < h { at(x, y, c as usize) } else { 0.0 }));
                            }
                        }
                    }
                    pieces.push(b);
                }
            }
        }
        let mut file = b"II*\0\0\0\0\0".to_vec();
        let mut offsets = vec![];
        for b in &pieces {
            offsets.push(file.len() as u32);
            file.extend(b);
        }
        let shorts = |v: u16| (0..n).flat_map(|_| v.to_le_bytes()).collect::<Vec<u8>>();
        let longs = |v: &[u32]| v.iter().flat_map(|o| o.to_le_bytes()).collect::<Vec<u8>>();
        let counts: Vec<u32> = pieces.iter().map(|b| b.len() as u32).collect();
        // Each entry: its tag, its kind (3 short, 4 long), how many, and those as bytes.
        let mut e: Vec<(u16, u16, u32, Vec<u8>)> = vec![
            (256, 4, 1, longs(&[w])),
            (257, 4, 1, longs(&[h])),
            (258, 3, n as u32, shorts(bits)),
            (259, 3, 1, 1u16.to_le_bytes().to_vec()),
            (262, 3, 1, (if n >= 3 { 2u16 } else { 1 }).to_le_bytes().to_vec()),
            (277, 3, 1, n.to_le_bytes().to_vec()),
            (284, 3, 1, (if planar { 2u16 } else { 1 }).to_le_bytes().to_vec()),
            (339, 3, n as u32, shorts(form)),
        ];
        let (ptag, ctag) = if tile.is_some() { (324, 325) } else { (273, 279) };
        e.push((ptag, 4, pieces.len() as u32, longs(&offsets)));
        e.push((ctag, 4, pieces.len() as u32, longs(&counts)));
        if let Some(t) = tile {
            e.extend([(322, 4, 1, longs(&[t])), (323, 4, 1, longs(&[t]))]);
        } else {
            e.push((278, 4, 1, longs(&[h])));
        }
        if let Some(x) = extra {
            e.push((338, 3, 1, x.to_le_bytes().to_vec()));
        }
        e.sort();
        // What doesn't fit in an entry's four bytes goes before the list, which points at it.
        let mut at = vec![];
        for (_, _, _, b) in &e {
            if b.len() > 4 {
                if file.len() % 2 == 1 {
                    file.push(0);
                }
                at.push(file.len() as u32);
                file.extend(b);
            } else {
                at.push(0);
            }
        }
        if file.len() % 2 == 1 {
            file.push(0);
        }
        let ifd = file.len() as u32;
        file[4..8].copy_from_slice(&ifd.to_le_bytes());
        file.extend((e.len() as u16).to_le_bytes());
        for ((tag, kind, count, b), o) in e.into_iter().zip(at) {
            file.extend(tag.to_le_bytes());
            file.extend(kind.to_le_bytes());
            file.extend(count.to_le_bytes());
            if b.len() > 4 {
                file.extend(o.to_le_bytes());
            } else {
                file.extend(&b);
                file.extend(vec![0; 4 - b.len()]);
            }
        }
        file.extend([0; 4]);
        file
    }

    mod half {
        /// A float as half of one, rounded down: enough for the steps these use.
        pub fn f16_bits(v: f32) -> u16 {
            let b = v.to_bits();
            let (s, e, m) = ((b >> 16) & 0x8000, ((b >> 23) & 255) as i32, b & 0x7fffff);
            if e == 0 {
                return s as u16;
            }
            (s | (((e - 112) as u32) << 10) | (m >> 13)) as u16
        }
    }

    /// Floats and 32-bit numbers in a TIFF, as Paint.NET 5.2.1 opened the same (measured 12/20):
    /// 32-bit floats are light, made Display P3; half floats light, made sRGB.
    #[test]
    fn tiffs_of_floats() {
        let ramp = |x: u32, y: u32, c: usize| match c {
            0 => x as f64 / 32.0,
            1 => [0.0, 0.05, 0.214, 0.5][(y / 5) as usize],
            2 => if y < 10 { 0.0 } else { 1.0 },
            _ => if x >= 20 { 0.5 } else { 1.0 },
        };
        let open = |file: Vec<u8>| {
            let d = read(&file).unwrap().doc;
            let px = |x, y| d.layers[0].px.get(x, y);
            (d.profile(), [px(16, 0), px(32, 0), px(39, 0), px(8, 6), px(8, 12), px(32, 19)])
        };
        let p3 = Some(crate::color::Known::P3.icc().to_vec());
        // Paint.NET's numbers, for the same light.
        let f32_rgb = [[172, 35, 23, 255], [234, 51, 35, 255], [255, 57, 40, 255], [128, 67, 22, 255], [135, 128, 247, 255], [245, 190, 251, 255]];
        for (planar, tile) in [(false, None), (true, None), (false, Some(16)), (true, Some(16))] {
            assert_eq!(open(wide_tiff(32, 3, 3, None, planar, tile, ramp)), (p3.clone(), f32_rgb), "{planar} {tile:?}");
        }
        let (_, a) = open(wide_tiff(32, 3, 4, Some(2), false, None, ramp));
        assert_eq!((a[1], a[5]), ([234, 51, 35, 128], [245, 190, 251, 128]));
        // Weakened by how much they cover: made whole, in light, first.
        let (_, a) = open(wide_tiff(32, 3, 4, Some(1), false, None, ramp));
        assert_eq!((a[0], a[1], a[2]), ([172, 35, 23, 255], [255, 73, 52, 128], [255, 80, 58, 128]));
        let (p, a) = open(wide_tiff(16, 3, 3, None, false, None, ramp));
        assert_eq!((p, a[0], a[3], a[4]), (None, [188, 0, 0, 255], [137, 63, 0, 255], [137, 127, 255, 255]));
        let (p, a) = open(wide_tiff(32, 3, 1, None, false, None, ramp));
        assert_eq!((p, a[0], a[3]), (p3.clone(), [188, 188, 188, 255], [137, 137, 137, 255]));
        let (p, a) = open(wide_tiff(32, 1, 3, None, false, None, ramp));
        assert_eq!((p, a[0], a[1], a[4]), (None, [128, 0, 0, 255], [255, 0, 0, 255], [64, 55, 255, 255]));
    }

    #[test]
    fn too_large_or_not_wanted() {
        let d = Document::new(17000, 3, [9, 9, 9, 255]);
        assert!(encode(&d, Kind::WebP, &usual(Kind::WebP)).unwrap_err().contains("16383"));
        let d = photo(900, 700, false);
        let stop = Stop::default();
        stop.stop();
        for kind in [Kind::WebP, Kind::Avif, Kind::JpegXl] {
            assert!(Flat::of(&d).encode(kind, &usual(kind), &stop).is_err(), "{kind:?}");
        }
    }

    #[test]
    fn settings_as_a_line() {
        for kind in Kind::ALL {
            let o = Options { quality: 33, dither: 2, chroma: Chroma::Full, rle: false, reduce: Reduce::MedianCut, ..usual(kind) };
            assert_eq!(Options::of_line(kind, &o.to_line()), Some(o));
        }
        for s in ["", "1", "9 9 9 9 9 9 9 9 9 9 9 9", "0 0 x 0 0 0 0 0 0 0 0 0"] {
            assert_eq!(Options::of_line(Kind::Png, s), None);
        }
        // A depth this kind doesn't have.
        assert_eq!(Options::of_line(Kind::Tga, &Options { depth: Depth::B1, ..usual(Kind::Png) }.to_line()), None);
    }

    #[test]
    fn damaged_files_are_refused_not_fatal() {
        let good = encode(&doc(), Kind::Pdn, &usual(Kind::Pdn)).unwrap();
        for cut in [0, 3, 6, 8, 40, good.len() / 2, good.len() - 1] {
            assert!(read(&good[..cut]).is_err(), "{cut}");
        }
        // A byte knocked over anywhere among the objects: an error or a picture, never a crash.
        let start = good.windows(4).position(|w| w == b"</pd").unwrap();
        for at in start..start + 4000 {
            let mut bad = good.clone();
            bad[at] ^= 0x55;
            let _ = read(&bad);
        }
        // The same for every other kind, cut off and knocked over.
        let d = photo(70, 50, true);
        for kind in Kind::ALL.into_iter().skip(1) {
            for lossless in [false, true] {
                let good = encode(&d, kind, &Options { lossless, ..usual(kind) }).unwrap();
                let step = (good.len() / 120).max(1);
                for at in (0..good.len()).step_by(step) {
                    let _ = read_as(&good[..at], Some(kind));
                    for with in [0x01, 0x55, 0xff] {
                        let mut bad = good.clone();
                        bad[at] ^= with;
                        let _ = read_as(&bad, Some(kind));
                    }
                }
            }
        }
        assert!(read(b"hello, this is a letter").is_err());
    }

    /// A size that nobody has the memory for is refused before anything is made for it: asking for
    /// it would end the program.
    #[test]
    fn sizes_that_cannot_be() {
        let d = photo(70, 50, false);
        let bytes = |kind| encode(&d, kind, &usual(kind)).unwrap();
        let with = |kind: Kind, at: usize, v: &[u8]| {
            let mut b = bytes(kind);
            b[at..at + v.len()].copy_from_slice(v);
            read_as(&b, Some(kind)).err().unwrap_or_else(|| panic!("{kind:?} was opened"))
        };
        let wide = (60_000_000i32).to_le_bytes();
        assert!(with(Kind::Bmp, 18, &[wide, wide].concat()).contains("60000000"));
        assert!(room(65_535, 65_535 * 64).unwrap_err().contains("memory"));
        assert!(room(0, 5).is_err() && room(1 << 40, 1 << 40).is_err());
        assert!(room(70, 50).is_ok());
    }

    #[test]
    fn saving_replaces_the_file_whole() {
        let dir = std::env::temp_dir().join(format!("thrivepaint-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, b"old").unwrap();
        save(&Document::new(5, 5, [1, 2, 3, 255]), &path, Kind::Png, &usual(Kind::Png)).unwrap();
        assert_eq!(open(&path).unwrap().doc.layers[0].px.get(4, 4), [1, 2, 3, 255]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(save(&Document::new(5, 5, [0; 4]), &dir.join("no/such/place.png"), Kind::Png, &usual(Kind::Png)).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
