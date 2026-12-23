//! Colors as amounts of light, the way blurs add them up: each times its alpha, so that what
//! can't be seen has no say. Which scale turns a stored number into light differs from effect to
//! effect, as it does in Paint.NET.

use crate::{geom::Rect, raster::Raster, Px};

/// Red, green and blue times alpha, and alpha. From 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(align(16))]
pub struct V4(pub [f32; 4]);

impl std::ops::Add for V4 {
    type Output = V4;
    #[inline(always)]
    fn add(self, o: V4) -> V4 {
        V4([self.0[0] + o.0[0], self.0[1] + o.0[1], self.0[2] + o.0[2], self.0[3] + o.0[3]])
    }
}

impl std::ops::Sub for V4 {
    type Output = V4;
    #[inline(always)]
    fn sub(self, o: V4) -> V4 {
        V4([self.0[0] - o.0[0], self.0[1] - o.0[1], self.0[2] - o.0[2], self.0[3] - o.0[3]])
    }
}

impl std::ops::Mul<f32> for V4 {
    type Output = V4;
    #[inline(always)]
    fn mul(self, k: f32) -> V4 {
        V4([self.0[0] * k, self.0[1] * k, self.0[2] * k, self.0[3] * k])
    }
}

/// How finely the way back is kept. It goes by the fourth root, which has room for dark colors.
const STEPS: usize = 4096;

pub struct Light {
    to: [f32; 256],
    /// Nothing for the scale the numbers are stored on.
    back: Option<Vec<u8>>,
}

impl Light {
    fn of(to: impl Fn(f64) -> f64, back: impl Fn(f64) -> f64) -> Light {
        Light {
            to: std::array::from_fn(|i| to(i as f64 / 255.0) as f32),
            back: Some((0..=STEPS).map(|i| (255.0 * back((i as f64 / STEPS as f64).powi(4)) + 0.5) as u8).collect()),
        }
    }

    /// As the numbers are stored.
    pub fn plain() -> Light {
        Light { to: std::array::from_fn(|i| i as f32 / 255.0), back: None }
    }

    /// By a power: 2.2 is close to real light, more lets bright colors win.
    pub fn power(g: f32) -> Light {
        let g = g as f64;
        Light::of(|v| v.powf(g), |v| v.powf(1.0 / g))
    }

    /// Real light, by the sRGB rule.
    pub fn real() -> Light {
        Light::of(
            |v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) },
            |v| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 },
        )
    }

    /// Both ways, for the graphics card.
    #[cfg(feature = "gpu")]
    pub(crate) fn tables(&self) -> (&[f32; 256], Option<&[u8]>) {
        (&self.to, self.back.as_deref())
    }

    /// The light of one channel.
    #[inline(always)]
    pub fn one(&self, v: u8) -> f32 {
        self.to[v as usize]
    }

    #[inline(always)]
    pub fn byte(&self, v: f32) -> u8 {
        let v = v.clamp(0.0, 1.0);
        match &self.back {
            None => (v * 255.0 + 0.5) as u8,
            Some(t) => t[(v.sqrt().sqrt() * STEPS as f32 + 0.5) as usize],
        }
    }

    #[inline(always)]
    pub fn load(&self, p: Px) -> V4 {
        let a = p[3] as f32 * (1.0 / 255.0);
        V4([self.one(p[0]) * a, self.one(p[1]) * a, self.one(p[2]) * a, a])
    }

    #[inline(always)]
    pub fn store(&self, v: V4) -> Px {
        let a = (v.0[3].min(1.0) * 255.0 + 0.5) as u8;
        if a == 0 {
            return [0; 4];
        }
        let k = 1.0 / v.0[3];
        [self.byte(v.0[0] * k), self.byte(v.0[1] * k), self.byte(v.0[2] * k), a]
    }
}

/// The light of the pixels of `area`, row after row, and of nothing where that reaches past the picture.
pub fn gather(px: &Raster, area: Rect, light: &Light, to: &mut [V4]) {
    let w = area.w().max(1) as usize;
    let mut row = vec![[0u8; 4]; w];
    for (y, to) in (area.y0..).zip(to.chunks_mut(w)) {
        px.read_row(area.x0, y, &mut row);
        to.iter_mut().zip(&row).for_each(|(t, p)| *t = light.load(*p));
    }
}

/// The same for squares of `k` pixels, on average; `area` counts in those. On all threads.
pub fn gather_small(px: &Raster, area: Rect, light: &Light, k: i32, to: &mut [V4]) {
    use rayon::prelude::*;
    let (w, n) = (area.w().max(1) as usize, k as usize);
    let share = 1.0 / (k * k) as f32;
    to.par_chunks_mut(w).enumerate().for_each_init(|| vec![[0u8; 4]; w * n], |row, (y, to)| {
        to.fill(V4::default());
        for d in 0..k {
            px.read_row(area.x0 * k, (area.y0 + y as i32) * k + d, row);
            for (t, p) in to.iter_mut().zip(row.chunks_exact(n)) {
                *t = p.iter().fold(*t, |t, p| t + light.load(*p));
            }
        }
        to.iter_mut().for_each(|t| *t = *t * share);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for l in [Light::plain(), Light::real(), Light::power(1.2), Light::power(2.2), Light::power(4.2)] {
            for a in [255u8, 128, 7] {
                for v in 0..=255u8 {
                    assert_eq!(l.store(l.load([v, 255 - v, 90, a])), [v, 255 - v, 90, a]);
                }
            }
            assert_eq!(l.store(l.load([200, 100, 50, 0])), [0; 4]);
        }
    }
}
