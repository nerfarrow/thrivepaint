//! How a layer is laid over what is under it. The fourteen modes a `.pdn` can hold,
//! in the order Paint.NET lists them.

use crate::Px;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[repr(u8)]
pub enum BlendMode {
    #[default]
    Normal = 0,
    Multiply,
    Additive,
    ColorBurn,
    ColorDodge,
    Reflect,
    Glow,
    Overlay,
    Difference,
    Negation,
    Lighten,
    Darken,
    Screen,
    Xor,
}

impl BlendMode {
    pub const ALL: [BlendMode; 14] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Additive,
        BlendMode::ColorBurn,
        BlendMode::ColorDodge,
        BlendMode::Reflect,
        BlendMode::Glow,
        BlendMode::Overlay,
        BlendMode::Difference,
        BlendMode::Negation,
        BlendMode::Lighten,
        BlendMode::Darken,
        BlendMode::Screen,
        BlendMode::Xor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Multiply => "Multiply",
            BlendMode::Additive => "Additive",
            BlendMode::ColorBurn => "Color Burn",
            BlendMode::ColorDodge => "Color Dodge",
            BlendMode::Reflect => "Reflect",
            BlendMode::Glow => "Glow",
            BlendMode::Overlay => "Overlay",
            BlendMode::Difference => "Difference",
            BlendMode::Negation => "Negation",
            BlendMode::Lighten => "Lighten",
            BlendMode::Darken => "Darken",
            BlendMode::Screen => "Screen",
            BlendMode::Xor => "Xor",
        }
    }

    /// The colour where both are solid. `a` is underneath, `b` on top, 0 to 1.
    #[inline(always)]
    fn mix(self, a: f32, b: f32) -> f32 {
        match self {
            BlendMode::Normal => b,
            BlendMode::Multiply => a * b,
            BlendMode::Additive => (a + b).min(1.0),
            BlendMode::ColorBurn => if b <= 0.0 { 0.0 } else { (1.0 - (1.0 - a) / b).max(0.0) },
            BlendMode::ColorDodge => if b >= 1.0 { 1.0 } else { (a / (1.0 - b)).min(1.0) },
            BlendMode::Reflect => if b >= 1.0 { 1.0 } else { (a * a / (1.0 - b)).min(1.0) },
            BlendMode::Glow => if a >= 1.0 { 1.0 } else { (b * b / (1.0 - a)).min(1.0) },
            BlendMode::Overlay => if a < 0.5 { 2.0 * a * b } else { 1.0 - 2.0 * (1.0 - a) * (1.0 - b) },
            BlendMode::Difference => (a - b).abs(),
            BlendMode::Negation => 1.0 - (1.0 - a - b).abs(),
            BlendMode::Lighten => a.max(b),
            BlendMode::Darken => a.min(b),
            BlendMode::Screen => a + b - a * b,
            BlendMode::Xor => (to_u8(a) ^ to_u8(b)) as f32 / 255.0,
        }
    }
}

#[inline(always)]
fn to_u8(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

/// What is added up while layers are laid on each other: colour times alpha, and alpha, 0 to 1.
/// Kept in fractions so that many layers don't add up rounding errors.
pub type Acc = [f32; 4];

/// sRGB's curve undone: how much light each of the 256 steps is, 0 to 1.
static LIGHT: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
    std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
});

/// As `acc_of`, with the colours as light: what mixing has to work in for a mix of black and
/// white to look half way (Paint.NET's "Gamma Corrected").
#[inline]
pub fn lit_of(p: Px) -> Acc {
    let a = p[3] as f32 / 255.0;
    [LIGHT[p[0] as usize] * a, LIGHT[p[1] as usize] * a, LIGHT[p[2] as usize] * a, a]
}

/// From light back to what `acc_of` gives.
#[inline]
pub fn unlit(c: Acc) -> Acc {
    if c[3] <= 0.0 {
        return [0.0; 4];
    }
    let srgb = |l: f32| {
        let l = l.clamp(0.0, 1.0);
        if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }
    };
    [srgb(c[0] / c[3]) * c[3], srgb(c[1] / c[3]) * c[3], srgb(c[2] / c[3]) * c[3], c[3]]
}

#[inline(always)]
pub fn acc_of(p: Px) -> Acc {
    let a = p[3] as f32 / 255.0;
    let k = a / 255.0;
    [p[0] as f32 * k, p[1] as f32 * k, p[2] as f32 * k, a]
}

#[inline(always)]
pub fn px_of(c: Acc) -> Px {
    if c[3] <= 0.0 {
        return [0; 4];
    }
    let k = 255.0 / c[3];
    let u = |v: f32| (v * k + 0.5).min(255.0) as u8;
    [u(c[0]), u(c[1]), u(c[2]), to_u8(c[3].min(1.0))]
}

/// Lays one pixel over another; `k` fades the one on top (a layer's opacity, a brush's edge).
#[inline(always)]
pub fn over(mode: BlendMode, under: Acc, top: Px, k: f32) -> Acc {
    let ta = top[3] as f32 / 255.0 * k;
    if ta <= 0.0 {
        return under;
    }
    let ua = under[3];
    let mut out = [0.0; 4];
    out[3] = ta + ua * (1.0 - ta);
    if mode == BlendMode::Normal {
        for i in 0..3 {
            out[i] = top[i] as f32 / 255.0 * ta + under[i] * (1.0 - ta);
        }
    } else {
        for i in 0..3 {
            let t = top[i] as f32 / 255.0;
            let u = if ua > 0.0 { (under[i] / ua).min(1.0) } else { 0.0 };
            out[i] = under[i] * (1.0 - ta) + t * ta * (1.0 - ua) + mode.mix(u, t) * ta * ua;
        }
    }
    out
}

/// A whole row of a layer over what has been added up so far.
pub fn over_row(mode: BlendMode, acc: &mut [Acc], row: &[Px], opacity: f32) {
    if mode == BlendMode::Normal {
        for (a, p) in acc.iter_mut().zip(row) {
            let ta = p[3] as f32 * (opacity / 255.0);
            let (k, keep) = (ta / 255.0, 1.0 - ta);
            *a = [p[0] as f32 * k + a[0] * keep, p[1] as f32 * k + a[1] * keep, p[2] as f32 * k + a[2] * keep, ta + a[3] * keep];
        }
    } else {
        for (a, p) in acc.iter_mut().zip(row) {
            *a = over(mode, *a, *p, opacity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(mode: BlendMode, under: Px, top: Px) -> Px {
        px_of(over(mode, acc_of(under), top, 1.0))
    }

    #[test]
    fn solid_on_solid() {
        let (a, b) = ([200, 100, 50, 255], [100, 200, 0, 255]);
        assert_eq!(one(BlendMode::Normal, a, b), b);
        assert_eq!(one(BlendMode::Multiply, a, b), [78, 78, 0, 255]);
        assert_eq!(one(BlendMode::Additive, a, b), [255, 255, 50, 255]);
        assert_eq!(one(BlendMode::Difference, a, b), [100, 100, 50, 255]);
        assert_eq!(one(BlendMode::Lighten, a, b), [200, 200, 50, 255]);
        assert_eq!(one(BlendMode::Darken, a, b), [100, 100, 0, 255]);
        assert_eq!(one(BlendMode::Xor, a, b), [200 ^ 100, 100 ^ 200, 50, 255]);
    }

    #[test]
    fn see_through_ends() {
        for m in BlendMode::ALL {
            // Nothing on top changes nothing; nothing underneath shows the top as it is.
            assert_eq!(one(m, [10, 20, 30, 255], [255, 255, 255, 0]), [10, 20, 30, 255], "{m:?}");
            assert_eq!(one(m, [0; 4], [10, 20, 30, 128]), [10, 20, 30, 128], "{m:?}");
        }
    }

    #[test]
    fn rows_match_single_pixels() {
        let under = [[10, 20, 30, 255], [0; 4], [255, 0, 255, 90]];
        let top = [[200, 50, 9, 128], [1, 2, 3, 77], [0, 255, 0, 200]];
        for m in BlendMode::ALL {
            let mut acc: Vec<Acc> = under.iter().map(|p| acc_of(*p)).collect();
            over_row(m, &mut acc, &top, 0.6);
            for i in 0..3 {
                let (a, b) = (px_of(acc[i]), px_of(over(m, acc_of(under[i]), top[i], 0.6)));
                for c in 0..4 {
                    assert!(a[c].abs_diff(b[c]) <= 1, "{m:?} {a:?} {b:?}");
                }
            }
        }
    }
}
