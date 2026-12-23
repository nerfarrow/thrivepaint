//! What `native.c` has, as the rest of `files` wants it.

use super::{exif, Chroma, Depth, Kind, Options};
use crate::{color, effect::Stop, raster::Raster, Px};
use std::ffi::{c_char, c_int, c_void, CStr};

#[repr(C)]
struct Part {
    at: *mut u8,
    n: usize,
}

impl Part {
    const NONE: Part = Part { at: std::ptr::null_mut(), n: 0 };

    fn of(v: &[u8]) -> Part {
        // Only ever read.
        Part { at: v.as_ptr().cast_mut(), n: v.len() }
    }

    fn taken(self) -> Vec<u8> {
        if self.at.is_null() {
            return vec![];
        }
        // SAFETY: the C side made it with malloc, `n` long, and nobody else has it.
        unsafe {
            let v = std::slice::from_raw_parts(self.at, self.n).to_vec();
            native_free(self.at.cast());
            v
        }
    }
}

#[repr(C)]
struct Got {
    w: u32,
    h: u32,
    px: *mut u8,
    icc: Part,
    exif: Part,
    xmp: Part,
    pages: u32,
    most: u64,
    primaries: u8,
    transfer: u8,
    deep: u8,
    peak: f64,
    why: [c_char; 200],
}

#[repr(C)]
struct Give {
    w: u32,
    h: u32,
    px: *const u8,
    icc: Part,
    exif: Part,
    xmp: Part,
    dpi: f64,
    clear: i32,
    quality: i32,
    lossless: i32,
    lossless_alpha: i32,
    effort: i32,
    preset: i32,
    chroma: i32,
    stop: *const u8,
}

/// What a JPEG XR file takes besides: `native.c` says what each is.
#[repr(C)]
struct Jxr {
    bits: i32,
    qp: [u8; 6],
    overlap: u8,
    camera: Part,
    place: Part,
    words: Part,
}

type Read = unsafe extern "C" fn(*const u8, usize, *mut Got) -> c_int;

unsafe extern "C" {
    fn native_free(p: *mut c_void);
    fn native_webp_read(data: *const u8, n: usize, got: *mut Got) -> c_int;
    fn native_webp_write(give: *const Give, out: *mut Part, why: *mut c_char) -> c_int;
    fn native_heif_read(data: *const u8, n: usize, got: *mut Got) -> c_int;
    fn native_heif_write(give: *const Give, av1: c_int, out: *mut Part, why: *mut c_char) -> c_int;
    fn native_jxl_read(data: *const u8, n: usize, got: *mut Got) -> c_int;
    fn native_jxl_write(give: *const Give, out: *mut Part, why: *mut c_char) -> c_int;
    fn native_tiff_read(data: *const u8, n: usize, got: *mut Got) -> c_int;
    fn native_jpeg_write(give: *const Give, out: *mut Part, why: *mut c_char) -> c_int;
    fn native_jxr_read(data: *const u8, n: usize, got: *mut Got) -> c_int;
    fn native_jxr_write(give: *const Give, jxr: *const Jxr, out: *mut Part, why: *mut c_char) -> c_int;
    #[cfg(test)]
    fn native_jxr_write_as(form: c_int, w: u32, h: u32, px: *mut u8, stride: usize, out: *mut Part, why: *mut c_char) -> c_int;
}

fn words(why: &[c_char; 200]) -> String {
    let b = why.map(|c| c as u8);
    CStr::from_bytes_until_nul(&b).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// What Paint.NET's JPEG XR files have at each quality from 1 to 99, read out of them (Paint.NET
/// 5.2.1, 12/20): the quantiser of brightness for the coarsest parts (the middle ones get the same)
/// and the finest, then of colour for the coarsest, middle and finest; and how much the blocks
/// overlap. 100 is lossless.
const JXR: [[u8; 6]; 99] = [
    [107, 116, 118, 128, 133, 2], [102, 112, 114, 124, 129, 2], [97, 106, 109, 117, 124, 2], [92, 101, 103, 113, 118, 2], [88, 98, 100, 110, 115, 2], [83, 93, 95, 104, 111, 2],
    [78, 86, 89, 98, 104, 2], [73, 82, 84, 95, 100, 2], [68, 78, 80, 89, 96, 2], [64, 72, 75, 84, 90, 2], [63, 71, 73, 83, 89, 2], [62, 70, 73, 82, 88, 2],
    [62, 70, 73, 82, 88, 2], [61, 69, 72, 82, 87, 2], [61, 69, 72, 82, 87, 2], [60, 69, 71, 81, 86, 2], [60, 69, 71, 81, 86, 2], [59, 68, 70, 80, 85, 2],
    [59, 68, 70, 80, 85, 2], [58, 67, 69, 80, 85, 2], [58, 67, 69, 80, 85, 2], [57, 66, 68, 79, 84, 2], [57, 66, 68, 79, 84, 2], [56, 66, 68, 78, 83, 2],
    [56, 66, 68, 78, 83, 2], [55, 65, 67, 77, 82, 2], [55, 65, 67, 77, 82, 2], [54, 64, 66, 76, 81, 2], [54, 64, 66, 76, 81, 2], [53, 63, 65, 74, 81, 2],
    [53, 63, 65, 74, 81, 2], [52, 62, 64, 73, 80, 2], [52, 62, 64, 73, 80, 2], [51, 61, 63, 72, 79, 2], [51, 61, 63, 72, 79, 2], [50, 59, 62, 71, 77, 2],
    [50, 59, 62, 71, 77, 2], [49, 58, 61, 69, 76, 2], [49, 58, 61, 69, 76, 2], [48, 56, 59, 68, 74, 2], [47, 55, 57, 67, 73, 1], [47, 55, 57, 67, 73, 1],
    [46, 54, 56, 66, 72, 1], [46, 54, 56, 66, 72, 1], [46, 54, 56, 66, 72, 1], [45, 53, 56, 66, 71, 1], [45, 53, 56, 66, 71, 1], [44, 53, 55, 65, 70, 1],
    [44, 53, 55, 65, 70, 1], [44, 53, 55, 65, 70, 1], [43, 52, 54, 64, 69, 1], [43, 52, 54, 64, 69, 1], [42, 51, 53, 64, 69, 1], [42, 51, 53, 64, 69, 1],
    [42, 51, 53, 64, 69, 1], [41, 50, 52, 63, 68, 1], [41, 50, 52, 63, 68, 1], [40, 50, 52, 62, 67, 1], [40, 50, 52, 62, 67, 1], [40, 50, 52, 62, 67, 1],
    [39, 49, 51, 61, 66, 1], [39, 49, 51, 61, 66, 1], [38, 48, 50, 60, 65, 1], [38, 48, 50, 60, 65, 1], [38, 48, 50, 60, 65, 1], [37, 47, 49, 58, 65, 1],
    [37, 47, 49, 58, 65, 1], [36, 46, 48, 57, 64, 1], [36, 46, 48, 57, 64, 1], [36, 46, 48, 57, 64, 1], [35, 45, 47, 56, 63, 1], [35, 45, 47, 56, 63, 1],
    [34, 43, 46, 55, 61, 1], [34, 43, 46, 55, 61, 1], [34, 43, 46, 55, 61, 1], [33, 42, 44, 53, 60, 1], [33, 42, 44, 53, 60, 1], [32, 40, 43, 52, 58, 1],
    [32, 40, 43, 52, 58, 1], [32, 40, 43, 52, 58, 1], [30, 38, 40, 50, 56, 1], [28, 37, 39, 49, 54, 1], [27, 36, 38, 48, 53, 1], [25, 34, 36, 47, 52, 1],
    [24, 34, 35, 46, 51, 1], [22, 32, 34, 44, 49, 1], [20, 30, 32, 41, 48, 1], [19, 29, 31, 40, 47, 1], [17, 26, 28, 37, 44, 1], [16, 24, 27, 36, 42, 0],
    [14, 21, 23, 34, 39, 0], [13, 20, 22, 32, 37, 0], [11, 17, 18, 29, 34, 0], [10, 15, 17, 26, 32, 0], [9, 14, 15, 24, 31, 0], [7, 11, 12, 19, 24, 0],
    [6, 9, 10, 16, 21, 0], [4, 6, 7, 11, 15, 0], [3, 5, 5, 9, 11, 0],
];
/// The quantisers for the library (1 = lossless) and the overlap.
fn jxr_quantisers(quality: u8) -> ([u8; 6], u8) {
    match quality {
        1..=99 => {
            let [y, yhp, u, ulp, uhp, overlap] = JXR[quality as usize - 1];
            ([y, y, yhp, u, ulp, uhp], overlap)
        }
        _ => ([1; 6], 0),
    }
}

/// For the tests: a JPEG XR of another kind of pixel (`native.c` lists them), written losslessly.
#[cfg(test)]
pub fn jxr_as(form: i32, w: u32, h: u32, px: &[u8], stride: usize) -> Result<Vec<u8>, String> {
    assert!(px.len() >= stride * h as usize);
    let mut px = px.to_vec();
    let (mut out, mut why) = (Part::NONE, [0; 200]);
    // SAFETY: `px` is `h` rows of `stride` bytes, and the library only reads it.
    let ok = unsafe { native_jxr_write_as(form, w, h, px.as_mut_ptr(), stride, &mut out, why.as_mut_ptr()) } != 0;
    let out = out.taken();
    if ok { Ok(out) } else { Err(words(&why)) }
}

pub struct Found {
    pub px: Raster,
    pub notes: exif::Parts,
    pub pages: u32,
}

/// The first picture in the file.
pub fn read(kind: Kind, data: &[u8]) -> Result<Found, String> {
    let f: Read = match kind {
        Kind::WebP => native_webp_read,
        Kind::Avif | Kind::Heic => native_heif_read,
        Kind::JpegXl => native_jxl_read,
        Kind::Tiff => native_tiff_read,
        Kind::JpegXr => native_jxr_read,
        _ => unreachable!("the others are read in Rust"),
    };
    let mut g = Got { w: 0, h: 0, px: std::ptr::null_mut(), icc: Part::NONE, exif: Part::NONE, xmp: Part::NONE, pages: 1, most: super::memory() / 12, primaries: 0, transfer: 0, deep: 0, peak: 0.0, why: [0; 200] };
    // SAFETY: `data` is as long as it says, and `g` is the C side's own structure with nothing in it.
    let ok = unsafe { f(data.as_ptr(), data.len(), &mut g) } != 0;
    let coded = color::Coded { primaries: g.primaries, transfer: g.transfer };
    let n = g.w as usize * g.h as usize;
    let px = ok.then(|| {
        if g.deep == 2 {
            // SAFETY: it says it read a picture, `w` by `h` by four floating-point numbers.
            let px = unsafe { std::slice::from_raw_parts(g.px.cast::<[f32; 4]>(), n) };
            color::scrgb(g.w, g.h, px)
        } else if g.deep != 0 {
            // SAFETY: it says it read a picture, `w` by `h` by four times 16 bits.
            let px = unsafe { std::slice::from_raw_parts(g.px.cast::<[u16; 4]>(), n) };
            color::tone_map(g.w, g.h, px, coded, g.peak)
        } else {
            // SAFETY: it says it read a picture, which is then `w` by `h` by four bytes.
            let px = unsafe { std::slice::from_raw_parts(g.px.cast::<Px>(), n) };
            if coded.hdr() {
                let deep: Vec<[u16; 4]> = px.iter().map(|p| p.map(|v| v as u16 * 257)).collect();
                color::tone_map(g.w, g.h, &deep, coded, g.peak)
            } else {
                Raster::from_pixels(g.w, g.h, px)
            }
        }
    });
    // SAFETY: made with malloc, and not used after this.
    unsafe { native_free(g.px.cast()) };
    let mut notes = exif::Parts { icc: g.icc.taken(), exif: g.exif.taken(), xmp: g.xmp.taken() };
    // Light in numbers is Rec. 709's colours whatever it says, and was brought down into Display P3.
    if g.deep == 2 {
        notes.icc = color::Known::P3.icc().to_vec();
    } else if notes.icc.is_empty() {
        notes.icc = if coded.hdr() { color::Known::P3.icc().to_vec() } else { coded.profile().unwrap_or_default() };
    }
    // A JPEG XL keeps a space it knows by name, not the profile it was given, and libjxl writes a
    // profile of its own for it when it is read: one of thrivePaint's own, if it is one of those.
    if kind == Kind::JpegXl && notes.icc.get(4..8) == Some(b"jxl ") {
        if let Some(k) = crate::color::Known::like(&notes.icc) {
            notes.icc = k.icc().to_vec();
        }
    }
    px.map(|px| Found { px, notes, pages: g.pages }).ok_or_else(|| words(&g.why))
}

pub struct Picture<'a> {
    pub w: u32,
    pub h: u32,
    pub px: &'a [Px],
    pub dpi: f64,
    pub notes: &'a exif::Parts,
}

/// Where it can, it gives up once nobody waits any more.
pub fn write(kind: Kind, p: &Picture, o: &Options, stop: &Stop) -> Result<Vec<u8>, String> {
    assert_eq!(p.px.len(), p.w as usize * p.h as usize);
    let g = Give {
        w: p.w,
        h: p.h,
        px: p.px.as_ptr().cast(),
        icc: Part::of(&p.notes.icc),
        exif: Part::of(&p.notes.exif),
        xmp: Part::of(&p.notes.xmp),
        dpi: p.dpi,
        clear: p.px.iter().any(|p| p[3] < 255) as i32,
        quality: o.quality.clamp(1, 100) as i32,
        lossless: o.lossless as i32,
        lossless_alpha: o.lossless_alpha as i32,
        effort: o.effort as i32,
        preset: o.preset as i32,
        chroma: match o.chroma {
            Chroma::Half => 420,
            Chroma::Wide => 422,
            Chroma::Full => 444,
        },
        stop: stop.flag(),
    };
    // A JPEG XR keeps the camera's and the place's notes in lists of their own, and of the picture's
    // own only some, which the library is handed one by one.
    let tags = if kind == Kind::JpegXr { exif::read(&p.notes.exif) } else { vec![] };
    let (camera, place, picture) = exif::apart(&tags);
    let own: Vec<u8> = picture.iter().flat_map(|t| [&t.id.to_le_bytes()[..], &t.kind.to_le_bytes(), &(t.data.len() as u32).to_le_bytes(), &t.data].concat()).collect();
    let (qp, overlap) = jxr_quantisers(o.quality);
    let bits = match o.depth {
        Depth::B24 => 24,
        Depth::B32 => 32,
        _ => if g.clear != 0 { 32 } else { 24 },
    };
    let jxr = Jxr { bits, qp, overlap, camera: Part::of(&camera), place: Part::of(&place), words: Part::of(&own) };
    let (mut out, mut why) = (Part::NONE, [0; 200]);
    let (o, y) = (&mut out, why.as_mut_ptr());
    // SAFETY: all that `g` points at lives until the call is over.
    let ok = unsafe {
        match kind {
            Kind::WebP => native_webp_write(&g, o, y),
            Kind::Avif | Kind::Heic => native_heif_write(&g, (kind == Kind::Avif) as c_int, o, y),
            Kind::JpegXl => native_jxl_write(&g, o, y),
            Kind::Jpeg => native_jpeg_write(&g, o, y),
            Kind::JpegXr => native_jxr_write(&g, &jxr, o, y),
            _ => unreachable!("the others are written in Rust"),
        }
    } != 0;
    let out = out.taken();
    if ok { Ok(out) } else { Err(words(&why)) }
}
