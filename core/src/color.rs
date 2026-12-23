//! Colour profiles (ICC): which colours a picture's numbers stand for. A picture without one is in
//! sRGB, as everywhere. The screen is taken to be sRGB too, as Paint.NET does with a display that is
//! not set up for HDR or wide colour: a picture with another profile is turned into sRGB to be shown.
//! The work is Little CMS's (`color.c`).

use crate::{raster::Raster, Px};
use rayon::prelude::*;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::OnceLock;

extern "C" {
    fn color_make(prim: *const f64, white: *const f64, curve: *const f64, name: *const c_char, n: *mut usize) -> *mut u8;
    fn color_name(icc: *const u8, n: usize, out: *mut c_char, cap: usize) -> c_int;
    fn color_transform(from: *const u8, nf: usize, to: *const u8, nt: usize) -> *mut c_void;
    fn color_run(t: *mut c_void, from: *const u8, to: *mut u8, pixels: usize);
    fn color_free(t: *mut c_void);
    fn color_free_bytes(p: *mut c_void);
}

/// What a picture without a profile is in, by the name its profile has everywhere.
pub const SRGB: &str = "sRGB IEC61966-2.1";

/// The profiles that are always there to pick, as Paint.NET has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    Srgb,
    Adobe,
    P3,
    Rec2020,
    ProPhoto,
}

impl Known {
    pub const ALL: [Known; 5] = [Known::Srgb, Known::Adobe, Known::P3, Known::Rec2020, Known::ProPhoto];

    /// As the list says it. Adobe RGB (1998)'s profile itself is called by the standard's name, opRGB.
    pub fn label(self) -> &'static str {
        match self {
            Known::Srgb => SRGB,
            Known::Adobe => "Adobe RGB (1998)",
            Known::P3 => "Display P3",
            Known::Rec2020 => "Rec. 2020",
            Known::ProPhoto => "ProPhoto RGB",
        }
    }

    /// The profile, made once from the space's published numbers. Adobe RGB (1998)'s calls itself by
    /// the standard's name.
    pub fn icc(self) -> &'static [u8] {
        static MADE: [OnceLock<Vec<u8>>; 5] = [const { OnceLock::new() }; 5];
        MADE[self as usize].get_or_init(|| {
            let (prim, white) = match self {
                Known::Srgb => (BT709, D65),
                Known::Adobe => ([0.64, 0.33, 0.21, 0.71, 0.15, 0.06], D65),
                Known::P3 => (P3, D65),
                Known::Rec2020 => (BT2020, D65),
                Known::ProPhoto => ([0.7347, 0.2653, 0.1596, 0.8404, 0.0366, 0.0001], [0.3457, 0.3585]),
            };
            let curve = match self {
                Known::Srgb | Known::P3 => SRGB_CURVE,
                Known::Adobe => [563.0 / 256.0, 1.0, 0.0, 0.0, 0.0],
                Known::Rec2020 => BT709_CURVE,
                Known::ProPhoto => [1.8, 1.0, 0.0, 1.0 / 16.0, 1.0 / 32.0],
            };
            made(prim, white, curve, if self == Known::Adobe { "opRGB" } else { self.label() }).expect("Little CMS made no profile")
        })
    }

    /// Which of them a profile is, if it is one of them byte for byte.
    pub fn of(icc: &[u8]) -> Option<Known> {
        Known::ALL.into_iter().find(|k| k.icc() == icc)
    }

    /// Which of them a profile does the same as, colour for colour (within a step), whatever its
    /// bytes. For profiles a library wrote itself for a space it knows by name, as libjxl does.
    pub fn like(icc: &[u8]) -> Option<Known> {
        name(icc)?;
        let steps = [0u8, 40, 90, 128, 170, 215, 255];
        let mut grid = Vec::with_capacity(steps.len().pow(3));
        for r in steps {
            for g in steps {
                for b in steps {
                    grid.push([r, g, b, 255]);
                }
            }
        }
        Known::ALL.into_iter().find(|k| match Convert::new(Some(icc), Some(k.icc())) {
            None => true,
            Some(c) => {
                let mut out = grid.clone();
                c.run(&mut out);
                out.iter().zip(&grid).all(|(a, b)| (0..3).all(|i| (a[i] as i32 - b[i] as i32).abs() <= 1))
            }
        })
    }
}

// Where a space's red, green and blue are (x, y each), its white, and its curve (ICC's parametric
// curve 3: y = (ax + b)^g above d, cx below; [g, a, b, c, d]).
const BT709: [f64; 6] = [0.64, 0.33, 0.30, 0.60, 0.15, 0.06];
const BT2020: [f64; 6] = [0.708, 0.292, 0.170, 0.797, 0.131, 0.046];
const P3: [f64; 6] = [0.680, 0.320, 0.265, 0.690, 0.150, 0.060];
const D65: [f64; 2] = [0.3127, 0.3290];
const SRGB_CURVE: [f64; 5] = [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045];
const BT709_CURVE: [f64; 5] = [1.0 / 0.45, 1.0 / 1.09929682680944, 0.09929682680944 / 1.09929682680944, 1.0 / 4.5, 0.018053968510807 * 4.5];

/// A profile from a space's numbers, as `made` there is.
fn made(prim: [f64; 6], white: [f64; 2], curve: [f64; 5], name: &str) -> Option<Vec<u8>> {
    let name = CString::new(name).ok()?;
    let mut n = 0;
    // SAFETY: reads the three arrays and the name; hands out a malloc'd block `n` long, or nothing.
    unsafe {
        let p = color_make(prim.as_ptr(), white.as_ptr(), curve.as_ptr(), name.as_ptr(), &mut n);
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, n).to_vec();
        color_free_bytes(p.cast());
        Some(v)
    }
}

/// What a file says of its colours by number instead of with a profile (ITU-T H.273, as AVIF, HEIC,
/// JPEG XL and PNG's cICP have it): where its red, green and blue are, and its curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coded {
    pub primaries: u8,
    pub transfer: u8,
}

impl Coded {
    /// Brighter than a screen's white can be: PQ or HLG.
    pub fn hdr(self) -> bool {
        matches!(self.transfer, 16 | 18)
    }

    fn primaries(self) -> Option<([f64; 6], [f64; 2], &'static str)> {
        match self.primaries {
            1 => Some((BT709, D65, "Rec. 709")),
            9 => Some((BT2020, D65, "Rec. 2020")),
            11 => Some((P3, [0.314, 0.351], "DCI-P3")),
            12 => Some((P3, D65, "Display P3")),
            _ => None,
        }
    }

    /// The profile a picture without one, but said this way, is in. None for sRGB, and for what
    /// can't be told, which is then taken for sRGB as it was before. As Paint.NET: Rec. 2020 and
    /// Display P3 are its own two.
    pub fn profile(self) -> Option<Vec<u8>> {
        let (curve, said) = match self.transfer {
            1 | 6 | 14 | 15 => (BT709_CURVE, "Rec. 709 curve"),
            // Not said: as almost everything is.
            2 | 13 => (SRGB_CURVE, "sRGB curve"),
            4 => ([2.2, 1.0, 0.0, 0.0, 0.0], "gamma 2.2"),
            5 => ([2.8, 1.0, 0.0, 0.0, 0.0], "gamma 2.8"),
            8 => ([1.0, 1.0, 0.0, 0.0, 0.0], "linear"),
            _ => return None,
        };
        match self.primaries {
            // Rec. 709's colours are sRGB's, and a file that says so is shown as sRGB whatever its
            // curve, as it always was.
            1 | 2 => None,
            9 if curve == BT709_CURVE => Some(Known::Rec2020.icc().to_vec()),
            12 if curve == SRGB_CURVE => Some(Known::P3.icc().to_vec()),
            _ => {
                let (prim, white, name) = self.primaries()?;
                made(prim, white, curve, &format!("{name}, {said}"))
            }
        }
    }
}

/// Where in XYZ a space's red, green and blue go (columns), its white being Y 1.
fn to_xyz(prim: [f64; 6], white: [f64; 2]) -> [[f64; 3]; 3] {
    let xyz = |x: f64, y: f64| [x / y, 1.0, (1.0 - x - y) / y];
    let (r, g, b, w) = (xyz(prim[0], prim[1]), xyz(prim[2], prim[3]), xyz(prim[4], prim[5]), xyz(white[0], white[1]));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let i = inverse(m);
    let s: Vec<f64> = (0..3).map(|k| (0..3).map(|j| i[k][j] * w[j]).sum()).collect();
    std::array::from_fn(|row| std::array::from_fn(|col| m[row][col] * s[col]))
}

fn inverse(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [
        [(e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det],
        [(f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det],
        [(d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det],
    ]
}

fn times(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

/// Brightness that stands for a screen's white in an HDR picture (ITU-R BT.2408), in nits.
const REFERENCE_WHITE: f64 = 203.0;

/// An HDR picture (PQ or HLG; red, green, blue and alpha in 16 bits each) brought down to what a screen
/// that isn't HDR shows, and in Display P3, which is what Paint.NET 5.2 does on opening one (measured
/// 12/20 against it to the step, PNG, AVIF and JPEG XL alike). Brightness 203 nits stands for the
/// middle, the brightest the file can be for white (`peak` nits; not said: all of PQ, 10,000, or
/// HLG's screen, 1,000), and the curve between is Reinhard's, by each pixel's brightest channel, so
/// its colour stays. HLG is first turned into light as BT.2100 has it for a 1,000-nit screen.
/// Paint.NET takes a PNG's stated peak for 10,000 too, and goes through Windows for HEIC, which loses
/// Rec. 2020's colours: here every kind is read the same way.
pub fn tone_map(w: u32, h: u32, px: &[[u16; 4]], coded: Coded, peak: f64) -> Raster {
    // HDR is all but always Rec. 2020; what isn't said is taken for that.
    let (prim, white, _) = coded.primaries().unwrap_or((BT2020, D65, ""));
    let into_p3 = times(inverse(to_xyz(P3, D65)), to_xyz(prim, white));
    let weights = to_xyz(prim, white)[1];
    let hlg = coded.transfer == 18;
    // Light for each of the 65,536 steps: nits for PQ, the scene's light (0 to 1) for HLG.
    static PQ: OnceLock<Vec<f64>> = OnceLock::new();
    static HLG: OnceLock<Vec<f64>> = OnceLock::new();
    let light = if hlg {
        HLG.get_or_init(|| {
            let a = 0.17883277;
            let (b, c) = (1.0 - 4.0 * a, 0.5 - a * (4.0 * a as f64).ln());
            (0..=u16::MAX).map(|v| v as f64 / 65535.0).map(|e| if e <= 0.5 { e * e / 3.0 } else { (((e - c) / a).exp() + b) / 12.0 }).collect()
        })
    } else {
        PQ.get_or_init(|| {
            let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
            let (c1, c2, c3) = (3424.0 / 4096.0, 2413.0 / 4096.0 * 32.0, 2392.0 / 4096.0 * 32.0);
            (0..=u16::MAX)
                .map(|v| (v as f64 / 65535.0).powf(1.0 / m2))
                .map(|p: f64| 10000.0 * ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1))
                .collect()
        })
    };
    let peak = if hlg { 1000.0 } else if peak > REFERENCE_WHITE { peak } else { 10000.0 };
    let top = peak / REFERENCE_WHITE;
    let mut out = vec![[0u8; 4]; px.len()];
    out.par_chunks_mut(w.max(1) as usize).zip(px.par_chunks(w.max(1) as usize)).for_each(|(to, from)| {
        for (o, p) in to.iter_mut().zip(from) {
            let mut rgb = [light[p[0] as usize], light[p[1] as usize], light[p[2] as usize]];
            if hlg {
                // BT.2100's step from the scene to a 1,000-nit screen: by brightness, gamma 1.2.
                let y: f64 = (0..3).map(|i| weights[i] * rgb[i]).sum();
                let k = 1000.0 * y.max(0.0).powf(0.2);
                rgb = rgb.map(|v| v * k);
            }
            let [r, g, b] = bring_down(rgb, top, &into_p3);
            *o = [r, g, b, ((p[3] as u32 * 255 + 32767) / 65535) as u8];
        }
    });
    Raster::from_pixels(w, h, &out)
}

/// Light in nits brought down to Display P3 for a screen whose white is `REFERENCE_WHITE` and whose
/// brightest is `top` times that: Reinhard's curve, by the brightest channel so the colour stays.
fn bring_down(rgb: [f64; 3], top: f64, into_p3: &[[f64; 3]; 3]) -> [u8; 3] {
    let m = rgb[0].max(rgb[1]).max(rgb[2]) / REFERENCE_WHITE;
    let s = if m > 0.0 { (1.0 + m / (top * top)) / (1.0 + m) / REFERENCE_WHITE } else { 0.0 };
    let lin = rgb.map(|v| v * s);
    std::array::from_fn(|r| {
        let v = (0..3).map(|k| into_p3[r][k] * lin[k]).sum::<f64>().clamp(0.0, 1.0);
        let e = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (e * 255.0).round() as u8
    })
}

/// How bright scRGB's 1 is, in nits.
const SCRGB_WHITE: f64 = 80.0;

/// A picture in scRGB (Windows' light in numbers: Rec. 709's colours, 1 is 80 nits, and brighter is
/// kept) brought down to Display P3 as an HDR picture is, which is what Paint.NET 5.2 does with a JPEG
/// XR of such numbers (measured 12/21 against it to the step, 18 colours from 0.002 to 100): the
/// brightest the picture gets is the top of the curve, and one no brighter than a screen's white is
/// only made darker, in proportion. Below 0 is 0.
pub fn scrgb(w: u32, h: u32, px: &[[f32; 4]]) -> Raster {
    let real = |v: f32| if v.is_finite() { v.max(0.0) as f64 } else { 0.0 };
    let brightest = px.par_iter().map(|p| real(p[0]).max(real(p[1])).max(real(p[2]))).reduce(|| 0.0, f64::max);
    let top = (brightest * SCRGB_WHITE).max(REFERENCE_WHITE) / REFERENCE_WHITE;
    let into_p3 = times(inverse(to_xyz(P3, D65)), to_xyz(BT709, D65));
    let mut out = vec![[0u8; 4]; px.len()];
    out.par_chunks_mut(w.max(1) as usize).zip(px.par_chunks(w.max(1) as usize)).for_each(|(to, from)| {
        for (o, p) in to.iter_mut().zip(from) {
            let [r, g, b] = bring_down([0, 1, 2].map(|c| real(p[c]) * SCRGB_WHITE), top, &into_p3);
            *o = [r, g, b, (real(p[3]).min(1.0) * 255.0).round() as u8];
        }
    });
    Raster::from_pixels(w, h, &out)
}

/// What a profile calls itself, if it is one for red, green and blue that can be used. One without a
/// name is called by its size.
pub fn name(icc: &[u8]) -> Option<String> {
    if icc.is_empty() {
        return Some(SRGB.into());
    }
    if let Some(k) = Known::of(icc) {
        return Some(k.label().into());
    }
    let mut out = [0 as c_char; 256];
    // SAFETY: reads `icc`, writes at most `out.len()` bytes, the last of them 0.
    let ok = unsafe { color_name(icc.as_ptr(), icc.len(), out.as_mut_ptr(), out.len()) } != 0;
    // SAFETY: ends in 0, see above.
    let s = unsafe { CStr::from_ptr(out.as_ptr()) }.to_string_lossy().trim().to_owned();
    ok.then(|| if s.is_empty() { format!("Color profile ({} bytes)", icc.len()) } else { s })
}

/// From the colours of one profile to those of another. Several threads can use one at once.
pub struct Convert(*mut c_void);

// SAFETY: made without Little CMS's one-pixel cache, it is only read after it was made.
unsafe impl Send for Convert {}
unsafe impl Sync for Convert {}

impl Convert {
    /// `None` for a profile means sRGB. There is none when the two are the same or one of them can't be used.
    pub fn new(from: Option<&[u8]>, to: Option<&[u8]>) -> Option<Convert> {
        let (from, to) = (from.unwrap_or_default(), to.unwrap_or_default());
        let same = |a: &[u8], b: &[u8]| a == b || (a.is_empty() && Known::of(b) == Some(Known::Srgb)) || (b.is_empty() && Known::of(a) == Some(Known::Srgb));
        if same(from, to) {
            return None;
        }
        // SAFETY: only reads the two.
        let t = unsafe { color_transform(from.as_ptr(), from.len(), to.as_ptr(), to.len()) };
        (!t.is_null()).then_some(Convert(t))
    }

    /// In place; how much each pixel covers stays.
    pub fn run(&self, px: &mut [Px]) {
        const STEP: usize = 1 << 16;
        for part in px.chunks_mut(STEP) {
            let p = part.as_mut_ptr().cast::<u8>();
            // SAFETY: Little CMS reads and writes `part.len()` pixels of 4 bytes, the same ones, which it allows.
            unsafe { color_run(self.0, p, p, part.len()) };
        }
    }

    pub fn one(&self, p: Px) -> Px {
        let mut v = [p];
        self.run(&mut v);
        v[0]
    }
}

impl Drop for Convert {
    fn drop(&mut self) {
        // SAFETY: made by color_transform, and nothing has it any more.
        unsafe { color_free(self.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_ones() {
        for k in Known::ALL {
            let icc = k.icc();
            assert!(icc.len() > 200 && &icc[36..40] == b"acsp" && &icc[16..20] == b"RGB ", "{k:?}");
            assert_eq!(name(icc).as_deref(), Some(k.label()));
            assert_eq!(Known::of(icc), Some(k));
        }
        assert!(Convert::new(Some(Known::Srgb.icc()), None).is_none());
        assert!(name(b"nothing like a profile").is_none());
    }

    /// As Paint.NET turned the test chart from Display P3 into sRGB (12/20, Paint.NET 5.2.1): colours
    /// sRGB has are the same, others are cut off at its edge. Within one step.
    #[test]
    fn display_p3_into_srgb() {
        let pairs = [
            ([255, 0, 0], [255, 0, 0]),
            ([200, 100, 50], [215, 93, 31]),
            ([50, 100, 200], [26, 101, 207]),
            ([230, 180, 150], [239, 177, 145]),
            ([20, 200, 120], [0, 204, 112]),
            ([240, 20, 90], [255, 0, 87]),
            ([128, 250, 10], [63, 254, 0]),
            ([180, 40, 200], [196, 10, 207]),
            ([128, 128, 128], [128, 128, 128]),
            ([100, 60, 30], [107, 58, 22]),
            ([160, 255, 160], [125, 255, 149]),
        ];
        let c = Convert::new(Some(Known::P3.icc()), None).expect("two profiles");
        for (from, want) in pairs {
            let got = c.one([from[0], from[1], from[2], 77]);
            assert_eq!(got[3], 77);
            for i in 0..3 {
                assert!((got[i] as i32 - want[i] as i32).abs() <= 1, "{from:?}: {got:?}, Paint.NET {want:?}");
            }
        }
    }

    /// Convert and Assign as steps, and the profile kept by every kind of file with room for one.
    #[test]
    fn in_a_picture() {
        use crate::{document::Document, editor::Editor, files::{self, Kind, Options}};
        let mut d = Document::new(4, 2, [200, 100, 50, 255]);
        d.set_profile(Some(Known::P3.icc()));
        assert_eq!(d.profile().as_deref(), Some(Known::P3.icc()));
        for kind in [Kind::Pdn, Kind::Png, Kind::Jpeg, Kind::WebP, Kind::Tiff, Kind::Avif, Kind::Heic, Kind::JpegXl] {
            let b = files::read(&files::encode(&d, kind, &Options::of(kind)).unwrap()).unwrap().doc;
            assert_eq!(b.profile().as_deref(), Some(Known::P3.icc()), "{kind:?}");
        }
        // JPEG XL hands back a profile libjxl writes for the space, which is taken for the one it is.
        // One it has no name for (ProPhoto's curve) is kept as it is, and its dark colours with it,
        // which libjxl would otherwise hand back as linear sRGB.
        for k in [Known::Adobe, Known::Rec2020, Known::ProPhoto] {
            let mut d = Document::new(8, 8, [6, 12, 24, 255]);
            d.set_profile(Some(k.icc()));
            let b = files::read(&files::encode(&d, Kind::JpegXl, &Options::of(Kind::JpegXl)).unwrap()).unwrap().doc;
            assert_eq!(b.profile().as_deref(), Some(k.icc()), "{k:?}");
            let p = b.flat().to_pixels()[0];
            assert!(p.iter().zip([6, 12, 24, 255]).all(|(a, b)| (*a as i32 - b).abs() <= 2), "{k:?} {p:?}");
        }

        let mut e = Editor::new(d.clone(), "Open Image");
        assert!(e.set_profile(None, true));
        assert_eq!(e.doc.profile(), None);
        let p = e.doc.flat().to_pixels()[0];
        assert!(p[..3].iter().zip([215, 93, 31]).all(|(a, b)| (*a as i32 - b).abs() <= 1), "{p:?}");
        assert_eq!(e.history.steps().last().map(|s| s.name), Some("Convert Color Profile"));
        // sRGB is said by having none, as a PNG of Paint.NET's has none.
        assert!(files::encode(&e.doc, Kind::Png, &Options::of(Kind::Png)).unwrap().windows(4).all(|w| w != b"iCCP"));

        let mut e = Editor::new(d, "Open Image");
        assert!(e.set_profile(Some(Known::Adobe.icc()), false));
        assert_eq!((e.doc.profile().as_deref(), e.doc.flat().to_pixels()[0]), (Some(Known::Adobe.icc()), [200, 100, 50, 255]));
        assert_eq!(e.history.steps().last().map(|s| s.name), Some("Assign Color Profile"));
        assert!(!e.set_profile(Some(b"no profile"), false));
    }

    /// HDR brought down as Paint.NET 5.2.1 does it, its numbers measured 12/20 from the same charts:
    /// PNG written here with cICP, and AVIF, HEIC and JPEG XL made by other programs (`tests/hdr`).
    /// Each patch is (nits of Rec. 2020's red, green, blue) → what Paint.NET made of it, in Display P3.
    #[test]
    fn hdr_as_paint_net() {
        use crate::files;
        let srgb = |c: [f64; 3], nits: f64| -> [f64; 3] {
            let lin = c.map(|v| { let v = v / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } });
            let m = [[0.6274, 0.3293, 0.0433], [0.0691, 0.9195, 0.0114], [0.0164, 0.0880, 0.8956]];
            std::array::from_fn(|i| nits * (0..3).map(|j| m[i][j] * lin[j]).sum::<f64>())
        };
        let g = |n: f64| [n, n, n];
        let pq_patches: Vec<([f64; 3], [u8; 3])> = vec![
            (g(1.0), [15, 15, 15]), (g(10.0), [61, 61, 61]), (g(100.0), [155, 155, 155]), (g(203.0), [188, 188, 188]),
            (g(1000.0), [235, 235, 235]), (g(10000.0), [255, 255, 255]), (srgb([255.0, 0.0, 0.0], 203.0), [188, 39, 26]),
            (srgb([50.0, 100.0, 200.0], 203.0), [50, 81, 160]), ([203.0, 0.0, 0.0], [214, 0, 5]), ([0.0, 1000.0, 0.0], [0, 243, 0]),
        ];
        let hlg_patches: Vec<([f64; 3], [u8; 3])> =
            vec![(g(10.0), [61, 61, 61]), (g(203.0), [191, 191, 191]), (g(400.0), [220, 220, 220]), (g(1000.0), [255, 255, 255]), (srgb([255.0, 0.0, 0.0], 203.0), [191, 40, 27])];
        let pq = |n: f64| {
            let (m1, m2, c1, c2, c3) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0, 3424.0 / 4096.0, 2413.0 / 4096.0 * 32.0, 2392.0 / 4096.0 * 32.0);
            let y = (n / 10000.0f64).powf(m1);
            ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
        };
        // BT.2100: from a 1,000-nit screen's light back to the scene's, then HLG's curve.
        let hlg = |rgb: [f64; 3]| {
            let (a, f) = (0.17883277, rgb.map(|v| v / 1000.0));
            let (b, c) = (1.0 - 4.0 * a, 0.5 - a * (4.0f64 * a).ln());
            let ys = (0.2627 * f[0] + 0.6780 * f[1] + 0.0593 * f[2]).powf(1.0 / 1.2);
            f.map(|v| if ys > 0.0 { v / ys.powf(0.2) } else { 0.0 }).map(|e: f64| if e <= 1.0 / 12.0 { (3.0 * e).sqrt() } else { a * (12.0 * e - b).ln() + c })
        };
        // A PNG of one pixel for each patch, 16 bits, said to be Rec. 2020 with that curve.
        let png = |signal: Vec<[f64; 3]>, transfer: u8| {
            let mut out = vec![];
            let mut e = png::Encoder::new(&mut out, signal.len() as u32, 1);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Sixteen);
            let mut w = e.write_header().unwrap();
            w.write_chunk(png::chunk::cICP, &[9, transfer, 0, 1]).unwrap();
            let data: Vec<u8> = signal.iter().flatten().flat_map(|v| ((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_be_bytes()).collect();
            w.write_image_data(&data).unwrap();
            drop(w);
            out
        };
        let check = |what: &str, doc: &crate::document::Document, at: &dyn Fn(usize) -> (u32, u32), want: &[([f64; 3], [u8; 3])]| {
            assert_eq!(doc.profile().as_deref(), Some(Known::P3.icc()), "{what}");
            let px = doc.flat();
            for (i, (_, w)) in want.iter().enumerate() {
                let (x, y) = at(i);
                let p = px.get(x as i32, y as i32);
                assert!((0..3).all(|k| (p[k] as i32 - w[k] as i32).abs() <= 1), "{what} patch {i}: {p:?}, Paint.NET {w:?}");
            }
        };
        let one = |i: usize| (i as u32, 0);
        let d = files::read(&png(pq_patches.iter().map(|p| p.0.map(pq)).collect(), 16)).unwrap().doc;
        check("PQ PNG", &d, &one, &pq_patches);
        let d = files::read(&png(hlg_patches.iter().map(|p| hlg(p.0)).collect(), 18)).unwrap().doc;
        check("HLG PNG", &d, &one, &hlg_patches);

        // The chart's patches, as `rig/mkhdr.py` lays them out.
        let chart = |i: usize| ((i % 8) as u32 * 40 + 20, (i / 8) as u32 * 40 + 20);
        let on = |idx: &'static [usize]| move |i: usize| chart(idx[i]);
        static PQ_AT: [usize; 10] = [1, 2, 4, 5, 7, 10, 11, 31, 21, 28];
        static HLG_AT: [usize; 5] = [2, 5, 6, 7, 11];
        for (what, data) in [("PQ AVIF", &include_bytes!("../tests/hdr/pq.avif")[..]), ("PQ JPEG XL", &include_bytes!("../tests/hdr/pq.jxl")[..])] {
            check(what, &files::read(data).unwrap().doc, &on(&PQ_AT), &pq_patches);
        }
        check("HLG HEIC", &files::read(include_bytes!("../tests/hdr/hlg.heic")).unwrap().doc, &on(&HLG_AT), &hlg_patches);
        // One that says how bright it gets has that for white: 1,000 nits.
        let d = files::read(include_bytes!("../tests/hdr/pq-clli.avif")).unwrap().doc;
        check("PQ AVIF, 1,000 nits at most", &d, &on(&[5, 6, 7]), &[(g(203.0), [191, 191, 191]), (g(400.0), [220, 220, 220]), (g(1000.0), [255, 255, 255])]);
    }

    /// A file that says its colours by number, not with a profile, gets the profile that is: as
    /// Paint.NET, its own Rec. 2020 and Display P3 for those two.
    #[test]
    fn scrgb_as_paint_net() {
        // Two pictures of scRGB patches (16 by 16 floating-point pixels each, in JPEG XR) and what Paint.NET
        // 5.2.1 showed for them, read from its PNGs: one no brighter than a screen's white, and one up to 100.
        let up_to_2: [([f32; 3], [u8; 3]); 6] = [
            ([1.0, 0.0, 0.0], [154, 30, 19]), ([0.0, 1.0, 0.0], [75, 166, 47]), ([0.0, 0.0, 1.0], [0, 0, 162]),
            ([0.5; 3], [123; 3]), ([2.0; 3], [230; 3]), ([0.2, 0.6, 0.9], [92, 132, 158]),
        ];
        let up_to_100: [([f32; 3], [u8; 3]); 12] = [
            ([2.54; 3], [188; 3]), ([3.0; 3], [194; 3]), ([5.0; 3], [213; 3]), ([10.0; 3], [231; 3]), ([25.0; 3], [245; 3]),
            ([100.0; 3], [255; 3]), ([0.01; 3], [13; 3]), ([0.002; 3], [3; 3]), ([-0.2, 0.5, 0.5], [48, 111, 112]),
            ([4.0, 1.0, 0.5], [193, 114, 85]), ([1.5, 0.0, 0.0], [150, 29, 19]), ([0.0; 3], [0; 3]),
        ];
        for patches in [&up_to_2[..], &up_to_100[..]] {
            let px: Vec<[f32; 4]> = patches.iter().map(|(c, _)| [c[0], c[1], c[2], 1.0]).collect();
            let got = scrgb(px.len() as u32, 1, &px).to_pixels();
            for ((c, want), g) in patches.iter().zip(&got) {
                assert!((0..3).all(|k| g[k].abs_diff(want[k]) <= 1) && g[3] == 255, "{c:?}: {g:?}, Paint.NET {want:?}");
            }
        }
    }

    #[test]
    fn by_number() {
        let c = |primaries, transfer| Coded { primaries, transfer }.profile();
        assert_eq!(c(9, 1).as_deref(), Some(Known::Rec2020.icc()));
        assert_eq!(c(12, 13).as_deref(), Some(Known::P3.icc()));
        assert_eq!(c(1, 13), None);
        assert_eq!(c(1, 1), None);
        assert_eq!(c(77, 13), None);
        assert_eq!(c(9, 99), None);
        let made = c(9, 13).unwrap();
        assert_eq!(name(&made).as_deref(), Some("Rec. 2020, sRGB curve"));
        // Its colours are Rec. 2020's: pure green there is outside of Display P3.
        let g = Convert::new(Some(&made), Some(Known::P3.icc())).unwrap().one([0, 255, 0, 255]);
        assert!(g[1] == 255 && g[0] == 0, "{g:?}");
    }

    #[test]
    fn there_and_back() {
        for k in [Known::Adobe, Known::P3, Known::Rec2020, Known::ProPhoto] {
            let (to, back) = (Convert::new(None, Some(k.icc())).unwrap(), Convert::new(Some(k.icc()), None).unwrap());
            for p in [[10u8, 20, 30, 255], [200, 100, 50, 255], [128, 128, 128, 0], [250, 250, 250, 9]] {
                let q = back.one(to.one(p));
                // Wide spaces give dark colours few steps of their own, so a dark one comes back a few off.
                assert!((0..4).all(|i| (q[i] as i32 - p[i] as i32).abs() <= if matches!(k, Known::ProPhoto | Known::Rec2020) { 3 } else { 2 }), "{k:?} {p:?} {q:?}");
            }
        }
    }
}

