//! The Effects menu: what makes each pixel out of others round it, or puts something new there.
//! As with the adjustments, the rules were measured in the pictures of Paint.NET's manual and read
//! in its change log; where those don't say, it says so here.

use crate::{
    adjust::{between, grey, Subject},
    blend::{acc_of, over, px_of, BlendMode},
    blur::{self, Rows},
    coverage::Mask,
    geom::{pt, Affine, Pt, Rect},
    light::{gather, gather_small, Light, V4},
    noise::scatter,
    rank,
    raster::{Raster, TILE},
    smear::{self, Wide},
    transform::{weight, Sampling},
    Px,
};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub use crate::{
    art::{Cut, Dabs, Linocut},
    dither::{Matrix, Reduce},
    render::{Fractal, Lay},
    smear::Edge,
    style::{Dot, Halftone},
    tiles::{Glass, Mosaic, Tiling},
    warp::{Pattern, RotateZoom, Shrink, Waveform, Waves},
};

/// Where something is round: from -1 to 1 across and down what is selected, 0 is the middle.
pub type Center = (f32, f32);

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Artistic.
    InkSketch { outline: f32, coloring: f32 },
    Linocut(Linocut),
    Mosaic(Mosaic),
    OilPainting { brush: i32, coarseness: i32 },
    PencilSketch { tip: f32, range: f32 },
    Pointillism(Dabs),
    StainedGlass(Glass),
    /// Blurs. `boost` is added to the gamma they work at, 2.2.
    Bokeh { radius: f32, boost: f32 },
    Fragment { count: u32, distance: f32, rotation: f32 },
    Gaussian { radius: f32, boost: f32 },
    Median { radius: i32, percentile: f32 },
    Motion { angle: f32, distance: f32, centered: bool, edge: Edge },
    Radial { angle: f32, center: Center },
    Sketch { radius: f32, percentile: f32, smoothness: u32 },
    Square { radius: f32, boost: f32 },
    Surface { radius: i32, threshold: f32 },
    Zoom { distance: f32, focus: f32, center: Center },
    /// Color. A `level` of 8 hands on all that a pixel is off.
    OrderedDither { matrix: Matrix, levels: u32, strength: f32, seed: u32 },
    Quantize { how: Reduce, colors: u32, level: u32, threshold: u8 },
    /// Distort.
    Bulge { amount: f32, center: Center, edge: Edge },
    Crystalize { size: i32, seed: u32 },
    Dents { scale: f32, refraction: f32, detail: f32, turbulence: f32, angle: f32, seed: u32 },
    FrostedGlass { far: f32, near: f32, diffusion: f32, smoothness: u32, seed: u32 },
    Morphology { width: i32, height: i32, erode: bool },
    Pixelate { size: i32, down: Shrink, up: Sampling },
    PolarInversion { amount: f32, center: Center, edge: Edge },
    Spherize { amount: f32, radius: f32, center: Center, edge: Edge },
    TileReflection { angle: f32, size: f32, curvature: f32, center: Center, edge: Edge },
    Twist { amount: f32, size: f32, center: Center },
    Waves(Waves),
    AddNoise { intensity: f32, saturation: f32, coverage: f32, seed: u32 },
    ReduceNoise { radius: i32, strength: f32 },
    DropShadow { radius: f32, distance: f32, angle: f32, opacity: f32, color: [u8; 3], only: bool },
    Glow { radius: f32, brightness: f32, contrast: f32 },
    RedEye(f32),
    Sharpen { amount: f32, threshold: f32 },
    SoftenPortrait { softness: f32, lighting: f32, warmth: f32 },
    Straighten { angle: f32, how: Sampling },
    Vignette { center: Center, radius: f32, strength: f32 },
    /// Render. A `seed` is which of many it is.
    Clouds { scale: f32, roughness: f32, seed: u32, colors: [Px; 2], lay: Lay },
    Fractal { kind: Fractal, factor: f32, zoom: f32, angle: f32, lay: Lay },
    Turbulence { octaves: u32, period: f32, sum: bool, seed: u32, lay: Lay },
    /// Stylize.
    EdgeDetect { strength: f32, blurring: f32, prewitt: bool, overlay: bool },
    Emboss(f32),
    Halftone(Halftone),
    Outline { thickness: i32, intensity: f32 },
    Relief(f32),
    /// Not in the Effects menu: Layers > Rotate / Zoom.
    RotateZoom(RotateZoom),
}

impl Effect {
    /// As it is called in the menu and in the history.
    pub fn name(&self) -> &'static str {
        match self {
            Effect::InkSketch { .. } => "Ink Sketch",
            Effect::Linocut(_) => "Linocut",
            Effect::Mosaic(_) => "Mosaic",
            Effect::OilPainting { .. } => "Oil Painting",
            Effect::PencilSketch { .. } => "Pencil Sketch",
            Effect::Pointillism(_) => "Pointillism",
            Effect::StainedGlass(_) => "Stained Glass",
            Effect::Bokeh { .. } => "Bokeh Blur",
            Effect::Fragment { .. } => "Fragment Blur",
            Effect::Gaussian { .. } => "Gaussian Blur",
            Effect::Median { .. } => "Median Blur",
            Effect::Motion { .. } => "Motion Blur",
            Effect::Radial { .. } => "Radial Blur",
            Effect::Sketch { .. } => "Sketch Blur",
            Effect::Square { .. } => "Square Blur",
            Effect::Surface { .. } => "Surface Blur",
            Effect::Zoom { .. } => "Zoom Blur",
            Effect::OrderedDither { .. } => "Ordered Dither",
            Effect::Quantize { .. } => "Quantize / Dither",
            Effect::Bulge { .. } => "Bulge",
            Effect::Crystalize { .. } => "Crystalize",
            Effect::Dents { .. } => "Dents",
            Effect::FrostedGlass { .. } => "Frosted Glass",
            Effect::Morphology { .. } => "Morphology",
            Effect::Pixelate { .. } => "Pixelate",
            Effect::PolarInversion { .. } => "Polar Inversion",
            Effect::Spherize { .. } => "Spherize",
            Effect::TileReflection { .. } => "Tile Reflection",
            Effect::Twist { .. } => "Twist",
            Effect::Waves(_) => "Waves",
            Effect::RotateZoom(_) => "Rotate / Zoom",
            Effect::AddNoise { .. } => "Add Noise",
            Effect::ReduceNoise { .. } => "Reduce Noise",
            Effect::DropShadow { .. } => "Drop Shadow",
            Effect::Glow { .. } => "Glow",
            Effect::RedEye(_) => "Red Eye Removal",
            Effect::Sharpen { .. } => "Sharpen",
            Effect::SoftenPortrait { .. } => "Soften Portrait",
            Effect::Straighten { .. } => "Straighten",
            Effect::Vignette { .. } => "Vignette",
            Effect::Clouds { .. } => "Clouds",
            Effect::Fractal { kind: Fractal::Julia, .. } => "Julia Fractal",
            Effect::Fractal { kind: Fractal::Mandelbrot { .. }, .. } => "Mandelbrot Fractal",
            Effect::Turbulence { .. } => "Turbulence",
            Effect::EdgeDetect { .. } => "Edge Detect",
            Effect::Emboss(_) => "Emboss",
            Effect::Halftone(_) => "Halftone",
            Effect::Outline { .. } => "Outline",
            Effect::Relief(_) => "Relief",
        }
    }

    /// It changes nothing at all, set like this.
    pub fn nothing(&self) -> bool {
        match *self {
            Effect::Bokeh { radius, .. } | Effect::Gaussian { radius, .. } | Effect::Square { radius, .. } => radius < 0.01,
            Effect::Fragment { distance, .. } | Effect::Motion { distance, .. } => distance < 0.01,
            Effect::Median { radius, .. } => radius < 1,
            Effect::Radial { angle, .. } => angle == 0.0,
            Effect::Sketch { radius, .. } => radius < 0.5,
            Effect::Zoom { distance, .. } => distance <= 1.0,
            Effect::AddNoise { intensity, coverage, .. } => intensity <= 0.0 || coverage <= 0.0,
            Effect::ReduceNoise { radius, strength } => radius < 1 || strength <= 0.0,
            Effect::DropShadow { opacity, only, .. } => opacity <= 0.0 && !only,
            Effect::RedEye(strength) | Effect::Vignette { strength, .. } => strength <= 0.0,
            Effect::Sharpen { amount, threshold } => amount <= 0.0 || threshold >= 1.0,
            Effect::Straighten { angle, .. } => angle == 0.0,
            Effect::Bulge { amount, .. } | Effect::PolarInversion { amount, .. } | Effect::Twist { amount, .. } => amount == 0.0,
            Effect::Spherize { amount, radius, .. } => amount == 0.0 || radius <= 0.0,
            Effect::Crystalize { size, .. } | Effect::Pixelate { size, .. } => size < 2,
            Effect::Dents { scale, refraction, .. } => scale * refraction <= 0.0,
            Effect::FrostedGlass { far, near, .. } => far.max(near) < 0.01,
            Effect::Morphology { width, height, .. } => width < 2 && height < 2,
            Effect::TileReflection { curvature, .. } => curvature == 0.0,
            Effect::Waves(Waves { amplitude, .. }) => amplitude == 0.0,
            Effect::RotateZoom(ref r) => r.nothing(),
            Effect::EdgeDetect { strength, overlay, .. } => strength <= 0.0 && overlay,
            Effect::Surface { .. } | Effect::Glow { .. } | Effect::SoftenPortrait { .. } => false,
            Effect::Clouds { .. } | Effect::Fractal { .. } | Effect::Turbulence { .. } => false,
            Effect::Emboss(_) | Effect::Halftone(_) | Effect::Outline { .. } | Effect::Relief(_) => false,
            Effect::OrderedDither { strength, .. } => strength <= 0.0,
            Effect::InkSketch { .. } | Effect::Linocut(_) | Effect::Mosaic(_) | Effect::OilPainting { .. } => false,
            Effect::PencilSketch { .. } | Effect::Pointillism(_) | Effect::StainedGlass(_) | Effect::Quantize { .. } => false,
        }
    }

    /// The same for another time. What goes by chance goes another way: noise would only get stronger
    /// where it is, and clouds over the same clouds are no more than those.
    pub fn again(&self) -> Effect {
        let mut e = self.clone();
        if let Effect::AddNoise { seed, .. } | Effect::Crystalize { seed, .. } | Effect::Dents { seed, .. } | Effect::FrostedGlass { seed, .. } | Effect::Clouds { seed, .. } | Effect::Turbulence { seed, .. } = &mut e {
            *seed = seed.wrapping_add(1);
        }
        if let Effect::Linocut(Linocut { seed, .. }) | Effect::Mosaic(Mosaic { seed, .. }) | Effect::Pointillism(Dabs { seed, .. }) | Effect::StainedGlass(Glass { seed, .. }) | Effect::OrderedDither { seed, .. } = &mut e {
            *seed = seed.wrapping_add(1);
        }
        e
    }
}

/// Lets go of work nobody waits for any more.
#[derive(Default)]
pub struct Stop(AtomicBool);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    /// For work that isn't done in Rust: not 0 once nobody waits.
    pub(crate) fn flag(&self) -> *const u8 {
        self.0.as_ptr().cast()
    }
}

/// What a pixel becomes the average of.
#[derive(Clone, Copy)]
enum Around {
    /// All round about, less the farther off.
    Bell(f32),
    Square(f32),
    Circle(f32),
}

impl Around {
    fn far(self) -> i32 {
        match self {
            Around::Bell(sigma) => blur::gauss_margin(sigma),
            Around::Square(r) => r as i32 + 2,
            Around::Circle(r) => (r + 0.5).ceil() as i32 + 2,
        }
    }

    /// How many pixels across may count as one, without anyone seeing it.
    fn shrink(self) -> i32 {
        let times = match self {
            Around::Bell(sigma) => sigma / 5.0,
            Around::Square(r) => r / 32.0,
            Around::Circle(r) => r / 24.0,
        };
        1 << times.max(1.0).log2() as i32
    }

    /// The same among pixels `k` times as large.
    fn smaller(self, k: i32) -> Around {
        let n = k as f32;
        match self {
            // Those blur a little themselves, and so does going back from them.
            Around::Bell(sigma) => Around::Bell((sigma * sigma - n * n / 4.0).sqrt() / n),
            Around::Square(r) => Around::Square((r + 0.5) / n - 0.5),
            Around::Circle(r) => Around::Circle(r / n),
        }
    }

    /// The part of `area` that has to be looked at. For a square, one pixel of nothing round the
    /// picture stands for all there is of it.
    fn seen(self, area: Rect, picture: Rect) -> Rect {
        if matches!(self, Around::Square(_)) { area.and(picture.grow(1)) } else { area }
    }

    fn run(self, v: &mut Rows<V4>) {
        match self {
            Around::Bell(sigma) => v.gauss(sigma),
            Around::Square(r) => v.square(r),
            Around::Circle(r) => v.circle(r, self.far() as usize),
        }
    }
}

/// Towards an angle, as the dials show it: 0 is right, 90 is up.
pub(crate) fn towards(degrees: f32) -> Pt {
    let a = (degrees as f64).to_radians();
    pt(a.cos(), -a.sin())
}

pub(crate) fn byte(v: f32) -> u8 {
    (v + 0.5) as u8
}

impl Subject {
    /// The layer with the effect. Nothing if it was stopped on the way.
    pub fn affected(&self, e: &Effect, stop: &Stop) -> Option<Raster> {
        if e.nothing() || self.area.is_empty() {
            return Some(self.px.clone());
        }
        let to = match *e {
            Effect::Gaussian { radius, boost } => self.soft(stop, &Light::power(2.2 + boost), Around::Bell(radius / 3.0), |l, v, _| l.store(v)),
            Effect::Square { radius, boost } => self.soft(stop, &Light::power(2.2 + boost), Around::Square(radius), |l, v, _| l.store(v)),
            // At the quality Paint.NET starts with, its circles come out this much smaller than they are said to be.
            Effect::Bokeh { radius, boost } => self.soft(stop, &Light::power(2.2 + boost), Around::Circle(radius * 11.0 / 12.0), |l, v, _| l.store(v)),
            Effect::Median { radius, percentile } => self.tiles(stop, |r| {
                let mut v = rank::percentile(&self.px, r, radius, percentile / 100.0, true);
                v.iter_mut().for_each(|p| *p = straight(*p));
                v
            }),
            Effect::Sketch { radius, percentile, smoothness } => {
                let spots = spots(radius, 5 * smoothness.max(1) as usize);
                self.tiles(stop, |r| rank::sketch(&self.px, r, &spots, percentile / 100.0))
            }
            Effect::Surface { radius, threshold } => self.tiles_held(stop, |r| rank::surface(&self.px, r, radius.max(1), threshold.max(0.5))),
            Effect::Fragment { count, distance, rotation } => {
                let n = count.max(1);
                let maps: Vec<_> = (0..n).map(|i| towards(rotation + 360.0 * i as f32 / n as f32)).map(|d| (Affine::translate(-d.x * distance as f64, -d.y * distance as f64), 1.0 / n as f32)).collect();
                let reach = self.area.grow(distance as i32 + 2);
                #[cfg(feature = "gpu")]
                match crate::card::copies(self, stop, Edge::Transparent, reach, &maps, None, &[]) {
                    Ok(v) => return (!stop.on()).then(|| self.laid(stop, &v)),
                    Err(crate::card::Not::Stopped) => return None,
                    Err(crate::card::Not::Here) => {}
                }
                let from = Wide::read(&self.px, reach, &Light::real(), Edge::Transparent);
                self.copies(stop, &[(&from, &maps)])
            }
            Effect::Motion { angle, distance, centered, edge } => {
                // A bell as wide as the even smear older versions made; how far it goes one way is my choice.
                let sigma = distance as f64 / 3f64.sqrt();
                let long = 3.0 * sigma;
                let d = towards(angle);
                self.along(stop, edge, (if centered { -long } else { 0.0 }, long), 1.0, !centered, long, |t| (-t * t / (2.0 * sigma * sigma)).exp(), |t| Affine::translate(-d.x * t, -d.y * t))
            }
            Effect::Radial { angle, center } => {
                let (c, a) = (self.center(center), (angle.abs().min(180.0) as f64).to_radians());
                let far = self.farthest(c);
                self.along(stop, Edge::Transparent, (-a, a), far, false, (a * far).min(2.0 * far), |_| 1.0, |t| round(c, Affine::rotate(t)))
            }
            Effect::Zoom { distance, focus, center } => {
                let (c, d) = (self.center(center), distance as f64);
                // In steps that each make it larger by as much, so that two in a row are one again.
                self.along(
                    stop,
                    Edge::Transparent,
                    (0.0, d.ln()),
                    self.farthest(c),
                    true,
                    2.0,
                    |t| (1.0 - (t.exp() - 1.0) / (d - 1.0)).max(0.0).powf(focus as f64) * t.exp(),
                    |t| round(c, Affine::scale((-t).exp(), (-t).exp())),
                )
            }
            Effect::AddNoise { intensity, saturation, coverage, seed } => self.noise(stop, intensity, saturation / 100.0, coverage / 100.0, seed),
            Effect::ReduceNoise { radius, strength } => {
                // Fitted to the one picture there is, at 0.40: towards what is a little darker than
                // most round about, unless that is something else altogether.
                let pull = 1.0 - (1.0 - strength).powf(1.8);
                self.tiles_held(stop, |r| {
                    let mut v = rank::percentile(&self.px, r, radius, 0.1 + 0.35 * strength, false);
                    for (m, o) in v.iter_mut().zip(self.part(r)) {
                        let near = std::mem::replace(m, o);
                        if o[3] == 0 {
                            continue;
                        }
                        for k in 0..3 {
                            let d = near[k] as f32 - o[k] as f32;
                            m[k] = byte(o[k] as f32 + d * pull / (1.0 + (d / 15.0).powi(2)));
                        }
                    }
                    v
                })
            }
            Effect::DropShadow { radius, distance, angle, opacity, color, only } => self.shadow(stop, radius / 3.0, towards(angle), distance as f64, opacity, color, only),
            Effect::Glow { radius, brightness, contrast } => {
                let light = bright(brightness, contrast);
                self.soft(stop, &Light::plain(), Around::Bell(radius / 2.0), move |l, v, p| px_of(over(BlendMode::Screen, acc_of(p), light(l.store(v)), 1.0)))
            }
            Effect::SoftenPortrait { softness, lighting, warmth } => {
                // How strong the lighting is, the manual doesn't show.
                let light = bright(lighting, 0.0);
                let warm = [1.0 + warmth / 100.0, 1.0, 1.0 - warmth / 100.0];
                self.soft(stop, &Light::plain(), Around::Bell(softness * 4.0 / 3.0), move |l, v, p| {
                    let g = warm.map(|k| byte(grey(p) * k));
                    px_of(over(BlendMode::Overlay, acc_of([g[0], g[1], g[2], p[3]]), light(l.store(v)), 1.0))
                })
            }
            // The extra red of a pupil goes; skin is not that red.
            Effect::RedEye(strength) => self.each_held(stop, move |_, _, p| {
                let other = (p[1] as f32 + p[2] as f32) / 2.0;
                let red = p[0] as f32;
                let t = ((red / other.max(1.0) - 1.35) / 0.3).clamp(0.0, 1.0);
                let k = t * t * (3.0 - 2.0 * t) * (1.0 - (1.0 - strength / 5.0).max(0.0).powf(1.5));
                [byte(red - k * (red - other).max(0.0)), p[1], p[2], p[3]]
            }),
            Effect::Sharpen { amount, threshold } => self.tiles_held(stop, |r| sharpen(&self.px, r, amount, threshold * 255.0)),
            Effect::Straighten { angle, how } => self.straighten(stop, angle, how),
            Effect::Vignette { center, radius, strength } => {
                let c = self.center(center);
                let far = (radius as f64 * self.area.w().max(self.area.h()) as f64).max(0.5);
                let light = Light::real();
                self.each_held(stop, |x, y, p| {
                    let d = ((x as f64 + 0.5 - c.x).powi(2) + (y as f64 + 0.5 - c.y).powi(2)) / (far * far);
                    let left = if d < 1.0 { (std::f64::consts::FRAC_PI_2 * d).cos().powi(4) as f32 } else { 0.0 };
                    let k = 1.0 - strength * (1.0 - left);
                    let one = |v: u8| light.byte(light.one(v) * k);
                    [one(p[0]), one(p[1]), one(p[2]), p[3]]
                })
            }
            Effect::Bulge { amount, center, edge } => self.bulge(stop, amount, center, edge),
            Effect::Crystalize { size, seed } => self.crystals(stop, size, seed),
            Effect::Dents { scale, refraction, detail, turbulence, angle, seed } => self.dents(stop, scale, refraction, detail, turbulence, angle, seed),
            Effect::FrostedGlass { far, near, diffusion, smoothness, seed } => self.frosted(stop, far, near, diffusion, smoothness, seed),
            Effect::Morphology { width, height, erode } => self.morphology(stop, width, height, erode),
            Effect::Pixelate { size, down, up } => self.pixelate(stop, size, down, up),
            Effect::PolarInversion { amount, center, edge } => self.polar(stop, amount, center, edge),
            Effect::Spherize { amount, radius, center, edge } => self.spherize(stop, amount, radius, center, edge),
            Effect::TileReflection { angle, size, curvature, center, edge } => self.mirrors(stop, angle, size, curvature, center, edge),
            Effect::Twist { amount, size, center } => self.twist(stop, amount, size, center),
            Effect::Waves(ref w) => self.waves(stop, w),
            Effect::RotateZoom(ref r) => self.rotate_zoom(stop, r),
            Effect::Clouds { scale, roughness, seed, colors, lay } => self.clouds(stop, scale, roughness, seed, colors, lay),
            Effect::Fractal { ref kind, factor, zoom, angle, lay } => self.fractal(stop, kind, factor, zoom, angle, lay),
            Effect::Turbulence { octaves, period, sum, seed, lay } => self.turbulence(stop, octaves, period, sum, seed, lay),
            Effect::EdgeDetect { strength, blurring, prewitt, overlay } => self.edges(stop, strength, blurring, prewitt, overlay),
            Effect::Emboss(angle) => self.emboss(stop, angle),
            Effect::Halftone(ref h) => self.halftone(stop, h),
            Effect::Outline { thickness, intensity } => self.outline(stop, thickness, intensity),
            Effect::Relief(angle) => self.relief(stop, angle),
            Effect::InkSketch { outline, coloring } => self.ink(stop, outline, coloring),
            Effect::Linocut(ref l) => self.linocut(stop, l),
            Effect::Mosaic(ref m) => self.mosaic(stop, m),
            Effect::OilPainting { brush, coarseness } => self.oil(stop, brush, coarseness),
            Effect::PencilSketch { tip, range } => self.pencil(stop, tip, range),
            Effect::Pointillism(ref d) => self.dabs(stop, d),
            Effect::StainedGlass(ref g) => self.glass(stop, g),
            Effect::OrderedDither { matrix, levels, strength, seed } => self.ordered(stop, matrix, levels, strength, seed),
            Effect::Quantize { how, colors, level, threshold } => self.quantize(stop, how, colors, level, threshold),
        };
        (!stop.on()).then_some(to)
    }

    // ---- writing it down ----

    /// `n` by `n` tiles at a time: `f` makes the pixels of a part of the picture. Only what is selected changes.
    pub(crate) fn by_tiles(&self, stop: &Stop, n: usize, held: bool, f: impl Fn(Rect) -> Vec<Px> + Sync) -> Raster {
        let mut to = self.px.clone();
        let mask = self.mask();
        to.remake(self.area, n, held, |r| (!stop.on()).then(|| f(r)), |x, y, row, new| mix(mask, x, y, row, new));
        if !held {
            to.tidy(self.area);
        }
        to
    }

    pub(crate) fn tiles(&self, stop: &Stop, f: impl Fn(Rect) -> Vec<Px> + Sync) -> Raster {
        self.by_tiles(stop, 1, false, f)
    }

    /// For what puts nothing where nothing was.
    pub(crate) fn tiles_held(&self, stop: &Stop, f: impl Fn(Rect) -> Vec<Px> + Sync) -> Raster {
        self.by_tiles(stop, 1, true, f)
    }

    /// Pixel by pixel, by its place and color. What can't be seen stays as it is.
    fn each_held(&self, stop: &Stop, f: impl Fn(i32, i32, Px) -> Px + Sync) -> Raster {
        self.tiles_held(stop, |r| {
            let mut v = self.part(r);
            for (y, row) in (r.y0..).zip(v.chunks_mut(r.w() as usize)) {
                (r.x0..).zip(row).filter(|(_, p)| p[3] > 0).for_each(|(x, p)| *p = f(x, y, *p));
            }
            v
        })
    }

    /// What was made of all that is selected, row after row, where it is selected.
    #[cfg(feature = "gpu")]
    pub(crate) fn laid(&self, stop: &Stop, made: &[Px]) -> Raster {
        let (a, w) = (self.area, self.area.w() as usize);
        self.tiles(stop, |r| {
            let mut v = Vec::with_capacity((r.w() * r.h()) as usize);
            for y in r.y0..r.y1 {
                let at = (y - a.y0) as usize * w + (r.x0 - a.x0) as usize;
                v.extend_from_slice(&made[at..at + r.w() as usize]);
            }
            v
        })
    }

    /// The pixels of a part, as they were.
    pub(crate) fn part(&self, r: Rect) -> Vec<Px> {
        let mut v = vec![[0; 4]; (r.w() * r.h()) as usize];
        (r.y0..).zip(v.chunks_mut(r.w().max(1) as usize)).for_each(|(y, row)| self.px.read_row(r.x0, y, row));
        v
    }

    /// A strip across at a time, for what works on whole rows on all threads; `far` is how far it looks.
    fn strips(&self, stop: &Stop, far: i32, mut f: impl FnMut(&mut Raster, Rect)) -> Raster {
        let side = TILE as i32;
        let high = (2 * far).max(1024) / side * side;
        let mut to = self.px.clone();
        let mut y = self.area.y0;
        while y < self.area.y1 && !stop.on() {
            let next = (y / side * side + high).min(self.area.y1);
            f(&mut to, Rect::new(self.area.x0, y, self.area.x1, next));
            y = next;
        }
        to.tidy(self.area);
        to
    }

    /// The light of all of it blurred; `show` makes a pixel of that and the one that was there.
    fn soft(&self, stop: &Stop, light: &Light, by: Around, show: impl Fn(&Light, V4, Px) -> Px + Sync) -> Raster {
        let k = by.shrink();
        if k == 1 {
            let far = by.far();
            return self.by_tiles(stop, 2, false, |r| {
                let a = by.seen(r.grow(far), self.px.bounds());
                let w = a.w() as usize;
                let mut v = Rows::new(vec![V4::default(); w * a.h() as usize], w, false);
                gather(&self.px, a, light, &mut v.v);
                by.run(&mut v);
                let mut out = self.part(r);
                for (y, row) in (r.y0..).zip(out.chunks_mut(r.w() as usize)) {
                    let from = &v.v[(y - a.y0) as usize * w + (r.x0 - a.x0) as usize..];
                    row.iter_mut().zip(from).for_each(|(p, v)| *p = show(light, *v, *p));
                }
                out
            });
        }
        // A wide blur of fewer, larger pixels: between those it runs on evenly.
        let by = by.smaller(k);
        let far = by.far();
        let (up, down) = (|v: i32| -(-v).div_euclid(k), |v: i32| v.div_euclid(k));
        let mut v = Rows::new(vec![], 1, true);
        self.strips(stop, far * k, |to, part| {
            let near = Rect::new(down(part.x0) - 1, down(part.y0) - 1, up(part.x1) + 1, up(part.y1) + 1);
            let a = by.seen(near.grow(far), Rect::new(0, 0, up(self.px.w as i32), up(self.px.h as i32)));
            let w = a.w() as usize;
            v.sized(w, a.h() as usize);
            gather_small(&self.px, a, light, k, &mut v.v);
            by.run(&mut v);
            let at = |p: i32, start: i32| {
                let p = (p as f32 + 0.5) / k as f32 - 0.5 - start as f32;
                (p as usize, p.fract())
            };
            self.lay(to, part, |x, y, row| {
                let (i, t) = at(y, a.y0);
                let (top, low) = (&v.v[i * w..][..w], &v.v[(i + 1) * w..][..w]);
                for (x, p) in (x..).zip(row) {
                    let (i, s) = at(x, a.x0);
                    let one = |r: &[V4]| r[i] * (1.0 - s) + r[i + 1] * s;
                    *p = show(light, one(top) * (1.0 - t) + one(low) * t, *p);
                }
            });
        })
    }

    /// Writes what `f` makes of each row, which it finds as it was.
    fn lay(&self, to: &mut Raster, part: Rect, f: impl Fn(i32, i32, &mut [Px]) + Sync) {
        let mask = self.mask();
        to.edit(part, |x, y, row| {
            let mut new = [[0u8; 4]; TILE];
            let new = &mut new[..row.len()];
            new.copy_from_slice(row);
            f(x, y, new);
            mix(mask, x, y, row, new);
        });
    }

    // ---- places ----

    /// A small picture of what is worked on, at most so large across and down.
    pub fn thumb(&self, size: u32) -> (u32, u32, Vec<Px>) {
        self.thumb_of(self.area, size)
    }

    /// The same of the whole layer.
    pub fn layer_thumb(&self, size: u32) -> (u32, u32, Vec<Px>) {
        self.thumb_of(self.px.bounds(), size)
    }

    fn thumb_of(&self, a: Rect, size: u32) -> (u32, u32, Vec<Px>) {
        let k = (size as f64 / a.w().max(a.h()).max(1) as f64).min(1.0);
        let small = |n: i32| ((n as f64 * k).round() as u32).max(1);
        let (w, h) = (small(a.w()), small(a.h()));
        // Up to 4 x 4 pixels have their say in each small one.
        let n = ((1.0 / k).ceil() as i32).clamp(1, 4);
        let at = |t: u32, s: i32, start: i32, end: i32| (start + ((t as f64 + (s as f64 + 0.5) / n as f64) / k) as i32).min(end - 1);
        let light = Light::plain();
        let px = (0..w * h).map(|i| {
            let sum = (0..n * n).fold(V4::default(), |sum, s| sum + light.load(self.px.get(at(i % w, s % n, a.x0, a.x1), at(i / w, s / n, a.y0, a.y1))));
            light.store(sum * (1.0 / (n * n) as f32))
        });
        (w, h, px.collect())
    }

    pub(crate) fn center(&self, c: Center) -> Pt {
        let a = self.area;
        pt(a.x0 as f64 + a.w() as f64 * (1.0 + c.0 as f64) / 2.0, a.y0 as f64 + a.h() as f64 * (1.0 + c.1 as f64) / 2.0)
    }

    /// How far the farthest corner is.
    fn farthest(&self, c: Pt) -> f64 {
        let a = self.area;
        [(a.x0, a.y0), (a.x1, a.y0), (a.x0, a.y1), (a.x1, a.y1)].iter().map(|p| c.dist(pt(p.0 as f64, p.1 as f64))).fold(1.0, f64::max)
    }

    // ---- one by one ----

    /// Copies over each other, in real light.
    fn copies(&self, stop: &Stop, from: &[(&Wide, &[(Affine, f32)])]) -> Raster {
        let light = Light::real();
        self.tiles(stop, |r| smear::over(from, r).into_iter().map(|v| light.store(v)).collect())
    }

    /// A blur along a way: `map` says where a pixel comes from after `t`, from `ends.0` to `ends.1`,
    /// and `weight` how much that counts. `scale` is what a step of one is in pixels, at most,
    /// and `far` how far away it ever looks.
    #[allow(clippy::too_many_arguments)]
    fn along(&self, stop: &Stop, edge: Edge, ends: (f64, f64), scale: f64, one_way: bool, far: f64, weight: impl Fn(f64) -> f64, map: impl Fn(f64) -> Affine) -> Raster {
        let plan = smear::plan(ends.0, ends.1, (ends.1 - ends.0) * scale, one_way, weight);
        let maps = |of: &[(f64, f32)]| -> Vec<(Affine, f32)> { of.iter().map(|(t, k)| (map(*t), *k)).collect() };
        let (near, after, round) = (maps(&plan.near), maps(&plan.far), maps(&plan.round));
        let short = plan.round.last().map_or(0.0, |l| l.0 * scale);
        let reach = |by: f64| self.area.grow(by.ceil().min(1e6) as i32 + 2);
        let bounds = self.px.bounds().grow(short.ceil() as i32 + 2);
        #[cfg(feature = "gpu")]
        {
            let mid = (!after.is_empty()).then(|| (reach(far).and(bounds), &round[..]));
            match crate::card::copies(self, stop, edge, reach(far + short), &near, mid, &after) {
                Ok(v) => return self.laid(stop, &v),
                Err(crate::card::Not::Stopped) => return self.px.clone(),
                Err(crate::card::Not::Here) => {}
            }
        }
        let from = Wide::read(&self.px, reach(far + short), &Light::real(), edge);
        if after.is_empty() {
            return self.copies(stop, &[(&from, &near)]);
        }
        let mid = from.smeared(reach(far).and(bounds), &round, &|| !stop.on());
        if near.is_empty() {
            drop(from);
            return self.copies(stop, &[(&mid, &after)]);
        }
        self.copies(stop, &[(&from, &near), (&mid, &after)])
    }

    fn noise(&self, stop: &Stop, intensity: f32, saturation: f32, coverage: f32, seed: u32) -> Raster {
        let bell = bell();
        let covered = (coverage.min(1.0) as f64 * (1u64 << 24) as f64) as u64;
        self.each_held(stop, |x, y, p| {
            let h = scatter((x as u64) << 32 ^ y as u64 ^ (seed as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            if h >> 40 >= covered {
                return p;
            }
            let n: [f32; 3] = std::array::from_fn(|k| bell[(h >> (12 * k)) as usize % BELL] * intensity);
            let l = 0.299 * n[0] + 0.587 * n[1] + 0.114 * n[2];
            let one = |k: usize| byte(p[k] as f32 + l + (n[k] - l) * saturation);
            [one(0), one(1), one(2), p[3]]
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn shadow(&self, stop: &Stop, sigma: f32, towards: Pt, distance: f64, opacity: f32, color: [u8; 3], only: bool) -> Raster {
        let light = Light::real();
        let color = V4([light.one(color[0]), light.one(color[1]), light.one(color[2]), 1.0]) * opacity.min(1.0);
        // Where a pixel's shadow comes from: whole steps, and what is left of one.
        let (dx, dy) = (-towards.x * distance, -towards.y * distance);
        let (ix, iy) = (dx.floor(), dy.floor());
        let (tx, ty) = ((dx - ix) as f32, (dy - iy) as f32);
        let (ix, iy) = (ix as i32, iy as i32);
        let far = blur::gauss_margin(sigma);
        let mut v = Rows::new(vec![], 1, true);
        self.strips(stop, far, |to, part| {
            let a = Rect::new(part.x0 + ix - far, part.y0 + iy - far, part.x1 + ix + far + 1, part.y1 + iy + far + 1);
            let w = a.w() as usize;
            v.sized(w, a.h() as usize);
            v.v.par_chunks_mut(w).enumerate().for_each_init(|| vec![[0u8; 4]; w], |row, (i, to)| {
                self.px.read_row(a.x0, a.y0 + i as i32, row);
                to.iter_mut().zip(row).for_each(|(t, p)| *t = p[3] as f32 / 255.0);
            });
            v.gauss(sigma);
            let v = &v.v[..];
            self.lay(to, part, |x, y, row| {
                let at = (y + iy - a.y0) as usize * w + (x + ix - a.x0) as usize;
                let (up, down) = (&v[at..][..row.len() + 1], &v[at + w..][..row.len() + 1]);
                for (i, p) in row.iter_mut().enumerate() {
                    let k = (up[i] * (1.0 - tx) + up[i + 1] * tx) * (1.0 - ty) + (down[i] * (1.0 - tx) + down[i + 1] * tx) * ty;
                    let under = color * k;
                    let top = if only { V4::default() } else { light.load(*p) };
                    // Solid things stay as they are to the last bit.
                    if only || p[3] < 255 {
                        *p = light.store(top + under * (1.0 - top.0[3]));
                    }
                }
            });
        })
    }

    /// Turned, and as much larger as it takes to fill what is selected again.
    fn straighten(&self, stop: &Stop, angle: f32, how: Sampling) -> Raster {
        let a = (angle as f64).to_radians();
        let (w, h) = (self.area.w() as f64, self.area.h() as f64);
        let k = a.cos() + a.sin().abs() * (h / w).max(w / h);
        let m = round(self.center((0.0, 0.0)), Affine::rotate(a).then(Affine::scale(1.0 / k, 1.0 / k)));
        let light = Light::real();
        let reach = match how {
            Sampling::Nearest => 0,
            Sampling::Bilinear => 1,
            Sampling::Bicubic => 2,
            Sampling::Lanczos => 3,
        };
        let edge = self.px.bounds();
        self.tiles(stop, |r| {
            let corner = |x: i32, y: i32| m.apply(pt(x as f64, y as f64));
            let a = Rect::around([corner(r.x0, r.y0), corner(r.x1, r.y0), corner(r.x0, r.y1), corner(r.x1, r.y1)]).grow(reach + 1).and(edge);
            let mut v = vec![V4::default(); a.w() as usize * a.h() as usize];
            gather(&self.px, a, &light, &mut v);
            // At the picture's edge the last pixel goes on.
            let at = |x: i32, y: i32| v[((y.clamp(a.y0, a.y1 - 1) - a.y0) * a.w() + x.clamp(a.x0, a.x1 - 1) - a.x0) as usize];
            let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    let p = m.apply(pt(x as f64 + 0.5, y as f64 + 0.5));
                    if reach == 0 {
                        out.push(light.store(at(p.x.floor() as i32, p.y.floor() as i32)));
                        continue;
                    }
                    let (fx, fy) = ((p.x - 0.5).floor(), (p.y - 0.5).floor());
                    let (tx, ty) = (p.x - 0.5 - fx, p.y - 0.5 - fy);
                    let mut across = [0.0f32; 6];
                    (1 - reach..=reach).zip(&mut across).for_each(|(i, k)| *k = weight(how, i as f64 - tx) as f32);
                    let mut sum = V4::default();
                    for j in 1 - reach..=reach {
                        let mut line = V4::default();
                        for (i, k) in (1 - reach..=reach).zip(&across) {
                            line = line + at(fx as i32 + i, fy as i32 + j) * *k;
                        }
                        sum = sum + line * weight(how, j as f64 - ty) as f32;
                    }
                    // The sharper ones overshoot.
                    let alpha = sum.0[3].clamp(0.0, 1.0);
                    out.push(light.store(V4([sum.0[0].clamp(0.0, alpha), sum.0[1].clamp(0.0, alpha), sum.0[2].clamp(0.0, alpha), alpha])));
                }
            }
            out
        })
    }
}

/// What is new goes where it is selected, partly where that is soft.
fn mix(mask: Option<&Mask>, x: i32, y: i32, row: &mut [Px], new: &[Px]) {
    let Some(m) = mask else { return row.copy_from_slice(new) };
    let mut cov = [0u8; TILE];
    m.read_row(x, y, &mut cov[..row.len()]);
    for ((p, q), k) in row.iter_mut().zip(new).zip(cov) {
        match k {
            0 => {}
            255 => *p = *q,
            _ => *p = between(*p, *q, k),
        }
    }
}

/// `m`, done round a point.
fn round(c: Pt, m: Affine) -> Affine {
    Affine::translate(-c.x, -c.y).then(m).then(Affine::translate(c.x, c.y))
}

/// Color that was times alpha, as it is stored.
pub(crate) fn straight(p: Px) -> Px {
    match p[3] as u32 {
        0 => [0; 4],
        255 => p,
        a => {
            let one = |v: u8| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
            [one(p[0]), one(p[1]), one(p[2]), p[3]]
        }
    }
}

/// As Brightness / Contrast does it, for each channel by itself.
fn bright(brightness: f32, contrast: f32) -> impl Fn(Px) -> Px + Sync {
    let k = if contrast > 0.0 { 100.0 / (100.0 - contrast).max(0.1) } else { (100.0 + contrast) / 100.0 };
    let t: [u8; 256] = std::array::from_fn(|v| byte(127.5 + (v as f32 - 127.5) * k + brightness));
    move |p| [t[p[0] as usize], t[p[1] as usize], t[p[2] as usize], p[3]]
}

/// Away from the average of the eight round it. Below the threshold (how that works is my choice) nothing changes.
fn sharpen(px: &Raster, r: Rect, amount: f32, threshold: f32) -> Vec<Px> {
    let w = r.w() as usize + 2;
    let mut v = vec![[0u8; 4]; w * (r.h() as usize + 2)];
    for (y, row) in (r.y0 - 1..).zip(v.chunks_mut(w)) {
        px.read_row(r.x0 - 1, y, row);
    }
    let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
    for y in 1..=r.h() as usize {
        for x in 1..=r.w() as usize {
            let at = y * w + x;
            let here = v[at];
            let mut sum = [0u32; 4];
            for q in [at - w - 1, at - w, at - w + 1, at - 1, at + 1, at + w - 1, at + w, at + w + 1] {
                let q = v[q];
                (0..3).for_each(|k| sum[k] += q[k] as u32 * q[3] as u32);
                sum[3] += q[3] as u32;
            }
            if sum[3] == 0 || here[3] == 0 {
                out.push(here);
                continue;
            }
            let d: [f32; 3] = std::array::from_fn(|k| here[k] as f32 - sum[k] as f32 / sum[3] as f32);
            let most = d.iter().fold(0.0f32, |a, d| a.max(d.abs()));
            let k = if threshold > 0.0 && most < threshold { 0.0 } else { amount };
            out.push([byte(here[0] as f32 + d[0] * k), byte(here[1] as f32 + d[1] * k), byte(here[2] as f32 + d[2] * k), here[3]]);
        }
    }
    out
}

/// Places in a circle, always the same ones.
fn spots(radius: f32, n: usize) -> Vec<(i32, i32)> {
    let part = |h: u64| h as f64 / (1u64 << 32) as f64;
    (0..n as u64)
        .map(|i| {
            let h = scatter(i + 1);
            let (d, a) = (radius as f64 * part(h >> 32).sqrt(), std::f64::consts::TAU * part(h & 0xffff_ffff));
            ((d * a.cos()).round() as i32, (d * a.sin()).round() as i32)
        })
        .collect()
}

const BELL: usize = 4096;

/// As many numbers, in the order of their size, as fall together on a bell curve one wide.
fn bell() -> Vec<f32> {
    const FINE: f64 = 2000.0;
    let mut v = Vec::with_capacity(BELL);
    let (mut sum, mut x) = (0.0f64, -6.0f64);
    while v.len() < BELL {
        let want = (v.len() as f64 + 0.5) / BELL as f64;
        while sum < want && x < 6.0 {
            sum += (-x * x / 2.0).exp() / (FINE * std::f64::consts::TAU.sqrt());
            x += 1.0 / FINE;
        }
        v.push(x as f32);
    }
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        document::{Document, Layer},
        selection::Selection,
    };
    use std::sync::Arc;

    pub const C: Center = (0.0, 0.0);

    /// Each of them, set so that it does something.
    fn all() -> Vec<Effect> {
        vec![
            Effect::Bokeh { radius: 5.0, boost: 0.0 },
            Effect::Bokeh { radius: 60.0, boost: 1.0 },
            Effect::Fragment { count: 4, distance: 8.0, rotation: 20.0 },
            Effect::Gaussian { radius: 6.0, boost: 0.0 },
            Effect::Gaussian { radius: 90.0, boost: -0.5 },
            Effect::Median { radius: 4, percentile: 50.0 },
            Effect::Motion { angle: 25.0, distance: 10.0, centered: true, edge: Edge::Clamp },
            Effect::Motion { angle: 25.0, distance: 80.0, centered: false, edge: Edge::Mirror },
            Effect::Radial { angle: 4.0, center: C },
            Effect::Radial { angle: 90.0, center: (0.5, -1.0) },
            Effect::Sketch { radius: 6.0, percentile: 50.0, smoothness: 3 },
            Effect::Square { radius: 5.0, boost: 0.0 },
            Effect::Square { radius: 100.0, boost: 0.0 },
            Effect::Surface { radius: 6, threshold: 30.0 },
            Effect::Zoom { distance: 1.25, focus: 2.0, center: C },
            Effect::AddNoise { intensity: 64.0, saturation: 100.0, coverage: 100.0, seed: 3 },
            Effect::ReduceNoise { radius: 8, strength: 0.4 },
            Effect::DropShadow { radius: 9.0, distance: 12.0, angle: -45.0, opacity: 0.75, color: [0; 3], only: false },
            Effect::DropShadow { radius: 9.0, distance: 12.0, angle: -45.0, opacity: 0.75, color: [9, 0, 200], only: true },
            Effect::Glow { radius: 6.0, brightness: 10.0, contrast: 10.0 },
            Effect::RedEye(3.0),
            Effect::Sharpen { amount: 2.0, threshold: 0.0 },
            Effect::SoftenPortrait { softness: 5.0, lighting: 0.0, warmth: 10.0 },
            Effect::Straighten { angle: 7.0, how: Sampling::Bicubic },
            Effect::Straighten { angle: 7.0, how: Sampling::Nearest },
            Effect::Vignette { center: C, radius: 0.5, strength: 1.0 },
            Effect::Bulge { amount: 0.45, center: C, edge: Edge::Clamp },
            Effect::Bulge { amount: -3.0, center: (0.9, 0.2), edge: Edge::Wrap },
            Effect::Crystalize { size: 8, seed: 1 },
            Effect::Crystalize { size: 250, seed: 1 },
            Effect::Dents { scale: 25.0, refraction: 50.0, detail: 10.0, turbulence: 10.0, angle: 0.0, seed: 1 },
            Effect::Dents { scale: 200.0, refraction: 200.0, detail: 100.0, turbulence: 100.0, angle: 70.0, seed: 1 },
            Effect::FrostedGlass { far: 5.0, near: 0.0, diffusion: 1.0, smoothness: 2, seed: 1 },
            Effect::FrostedGlass { far: 2.0, near: 90.0, diffusion: 0.0, smoothness: 1, seed: 1 },
            Effect::Morphology { width: 5, height: 4, erode: false },
            Effect::Morphology { width: 1, height: 100, erode: true },
            Effect::Pixelate { size: 2, down: Shrink::Multisample, up: Sampling::Nearest },
            Effect::Pixelate { size: 37, down: Shrink::FineBicubic, up: Sampling::Bicubic },
            Effect::PolarInversion { amount: 1.0, center: C, edge: Edge::Mirror },
            Effect::Spherize { amount: 50.0, radius: 100.0, center: C, edge: Edge::Clamp },
            Effect::TileReflection { angle: 30.0, size: 40.0, curvature: 8.0, center: C, edge: Edge::Mirror },
            Effect::Twist { amount: 30.0, size: 1.0, center: C },
            Effect::RotateZoom(RotateZoom { angle: 30.0, roll: 40.0, direction: -60.0, quality: 2, ..Default::default() }),
            Effect::Twist { amount: -200.0, size: 2.0, center: (-1.0, 1.0) },
            Effect::Clouds { scale: 250.0, roughness: 0.5, seed: 1, colors: [[0, 0, 0, 255], [255; 4]], lay: Some(BlendMode::Normal) },
            Effect::Clouds { scale: 2.0, roughness: 1.0, seed: 1, colors: [[9, 0, 0, 0], [255, 9, 0, 90]], lay: None },
            Effect::Fractal { kind: Fractal::Julia, factor: 4.0, zoom: 1.0, angle: 0.0, lay: None },
            Effect::Fractal { kind: Fractal::Mandelbrot { invert: true }, factor: 10.0, zoom: 0.0, angle: 30.0, lay: Some(BlendMode::Multiply) },
            Effect::Turbulence { octaves: 4, period: 100.0, sum: false, seed: 1, lay: Some(BlendMode::Normal) },
            Effect::Turbulence { octaves: 15, period: 1.0, sum: true, seed: 1, lay: None },
            Effect::EdgeDetect { strength: 0.5, blurring: 0.0, prewitt: false, overlay: false },
            Effect::EdgeDetect { strength: 1.0, blurring: 10.0, prewitt: true, overlay: true },
            Effect::Emboss(0.0),
            Effect::Halftone(Halftone { pattern: Dot::Dots, mono: true, size: 8.0, angle: 0.0, black: 75.0, softness: 0.0 }),
            Effect::Halftone(Halftone { pattern: Dot::Lines, mono: false, size: 2.0, angle: 50.0, black: 100.0, softness: 100.0 }),
            Effect::Outline { thickness: 3, intensity: 50.0 },
            Effect::Relief(45.0),
            Effect::InkSketch { outline: 50.0, coloring: 50.0 },
            Effect::Linocut(Linocut { lines: Cut::Parallel, angle: 45.0, spacing: 8.0, contrast: 1.0, gamma: 1.0, roughness: 20.0, ink: [0; 3], paper: [245, 242, 233], seed: 1 }),
            Effect::Linocut(Linocut { lines: Cut::Contour, angle: 0.0, spacing: 64.0, contrast: 0.2, gamma: 2.0, roughness: 100.0, ink: [0; 3], paper: [245, 242, 233], seed: 1 }),
            Effect::Linocut(Linocut { lines: Cut::CrossHatch, angle: 90.0, spacing: 2.0, contrast: 2.0, gamma: 0.2, roughness: 0.0, ink: [0; 3], paper: [245, 242, 233], seed: 1 }),
            Effect::OilPainting { brush: 3, coarseness: 50 },
            Effect::OilPainting { brush: 8, coarseness: 255 },
            Effect::PencilSketch { tip: 2.0, range: 0.0 },
            Effect::PencilSketch { tip: 20.0, range: -20.0 },
            Effect::Pointillism(Dabs { size: 12.0, fill: 141.0, tone: 100.0, scatter: 100.0, hues: 25.0, ground: [255; 4], seed: 1 }),
            Effect::Pointillism(Dabs { size: 64.0, fill: 10.0, tone: 0.0, scatter: 0.0, hues: 100.0, ground: [0; 4], seed: 1 }),
            Effect::StainedGlass(Glass { size: 20.0, middle: false, border: 15.0, bevel: 50.0, light: 135.0, color: [0; 3], seed: 1 }),
            Effect::StainedGlass(Glass { size: 200.0, middle: true, border: 100.0, bevel: 100.0, light: 0.0, color: [9, 0, 0], seed: 1 }),
            Effect::OrderedDither { matrix: Matrix::Bayer(8), levels: 4, strength: 100.0, seed: 1 },
            Effect::OrderedDither { matrix: Matrix::BlueNoise, levels: 2, strength: 50.0, seed: 1 },
            Effect::Quantize { how: Reduce::Octree, colors: 14, level: 7, threshold: 128 },
            Effect::Quantize { how: Reduce::MedianCut, colors: 2, level: 0, threshold: 0 },
        ]
        .into_iter()
        .chain(Pattern::ALL.into_iter().zip(Waveform::ALL.into_iter().cycle()).map(|(pattern, form)| {
            Effect::Waves(Waves { pattern, form, amplitude: 10.0, length: 10.0, lobes: 6.0, damping: 1.0, angle: 20.0, phase: 30.0, center: (0.1, 0.0), edge: Edge::Transparent })
        }))
        .chain(Tiling::ALL.into_iter().zip([4.0, 24.0, 200.0].into_iter().cycle()).map(|(shape, size)| {
            Effect::Mosaic(Mosaic { shape, size, bevel: 20.0, grout: 4.0, color: [128; 3], middle: size > 99.0, light: 135.0, lightness: size / 4.0, shift: size / 8.0, anchor: (0.3, 0.0), seed: 1 })
        }))
        .collect()
    }

    pub fn doc(w: u32, h: u32, f: impl Fn(i32, i32) -> Px) -> Document {
        let px: Vec<Px> = (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))).map(|(x, y)| f(x, y)).collect();
        Document::of(w, h, vec![Layer::new("Background", Raster::from_pixels(w, h, &px))])
    }

    /// Something of everything: red parts, see-through ones, and nothing.
    pub fn busy(w: u32, h: u32) -> Document {
        doc(w, h, |x, y| match (x / 40 + y / 40) % 4 {
            0 => [(x * 7 % 256) as u8, (y * 5 % 256) as u8, 90, 255],
            1 => [230, 20, 30, 255],
            2 => [90, (x * y % 256) as u8, 200, 120],
            _ => [0; 4],
        })
    }

    pub fn run(d: &Document, e: &Effect) -> Raster {
        Subject::of(d).affected(e, &Stop::default()).unwrap()
    }

    #[test]
    fn each_does_something() {
        let d = busy(300, 200);
        for e in all() {
            assert!(!e.nothing(), "{e:?}");
            let to = run(&d, &e);
            assert!(!to.changed_from(&d.layer().px).is_empty(), "{e:?}");
            assert_eq!(to.bounds(), d.bounds());
            // What can't be seen has no color.
            assert!(to.to_pixels().iter().all(|p| p[3] > 0 || *p == [0; 4]), "{e:?}");
        }
    }

    #[test]
    fn set_to_nothing() {
        let d = busy(300, 200);
        let s = Subject::of(&d);
        for e in [
            Effect::Bokeh { radius: 0.0, boost: 1.0 },
            Effect::Fragment { count: 9, distance: 0.0, rotation: 5.0 },
            Effect::Gaussian { radius: 0.0, boost: 0.0 },
            Effect::Median { radius: 0, percentile: 9.0 },
            Effect::Motion { angle: 3.0, distance: 0.0, centered: false, edge: Edge::Wrap },
            Effect::Radial { angle: 0.0, center: C },
            Effect::Sketch { radius: 0.0, percentile: 9.0, smoothness: 4 },
            Effect::Square { radius: 0.0, boost: 0.0 },
            Effect::Zoom { distance: 1.0, focus: 2.0, center: C },
            Effect::AddNoise { intensity: 0.0, saturation: 100.0, coverage: 100.0, seed: 0 },
            Effect::AddNoise { intensity: 90.0, saturation: 100.0, coverage: 0.0, seed: 0 },
            Effect::ReduceNoise { radius: 0, strength: 1.0 },
            Effect::ReduceNoise { radius: 9, strength: 0.0 },
            Effect::DropShadow { radius: 9.0, distance: 12.0, angle: 0.0, opacity: 0.0, color: [0; 3], only: false },
            Effect::RedEye(0.0),
            Effect::Sharpen { amount: 0.0, threshold: 0.0 },
            Effect::Straighten { angle: 0.0, how: Sampling::Bicubic },
            Effect::Vignette { center: C, radius: 1.0, strength: 0.0 },
            Effect::Bulge { amount: 0.0, center: C, edge: Edge::Wrap },
            Effect::Dents { scale: 25.0, refraction: 0.0, detail: 10.0, turbulence: 10.0, angle: 0.0, seed: 1 },
            Effect::FrostedGlass { far: 0.0, near: 0.0, diffusion: 1.0, smoothness: 2, seed: 1 },
            Effect::Morphology { width: 1, height: 1, erode: false },
            Effect::PolarInversion { amount: 0.0, center: C, edge: Edge::Mirror },
            Effect::Spherize { amount: 50.0, radius: 0.0, center: C, edge: Edge::Clamp },
            Effect::TileReflection { angle: 30.0, size: 40.0, curvature: 0.0, center: C, edge: Edge::Mirror },
            Effect::Twist { amount: 0.0, size: 1.0, center: C },
            Effect::RotateZoom(RotateZoom { quality: 4, tiling: Edge::Mirror, ..Default::default() }),
            Effect::EdgeDetect { strength: 0.0, blurring: 5.0, prewitt: false, overlay: true },
        ] {
            assert!(e.nothing(), "{e:?}");
            assert!(s.affected(&e, &Stop::default()).unwrap().changed_from(s.before()).is_empty(), "{e:?}");
        }
    }

    #[test]
    fn stopped() {
        let d = busy(300, 200);
        let stop = Stop::default();
        stop.stop();
        for e in all() {
            assert!(Subject::of(&d).affected(&e, &stop).is_none(), "{e:?}");
        }
    }

    /// An even picture has nothing to blur, whatever its size, also at its edges where that goes on.
    #[test]
    fn even_stays_even() {
        for (w, h) in [(1, 1), (1, 300), (257, 2), (300, 200)] {
            let d = doc(w, h, |_, _| [200, 120, 33, 255]);
            for e in [
                Effect::Motion { angle: 40.0, distance: 300.0, centered: true, edge: Edge::Clamp },
                Effect::Motion { angle: 40.0, distance: 30.0, centered: false, edge: Edge::Wrap },
                Effect::Motion { angle: 40.0, distance: 30.0, centered: false, edge: Edge::Mirror },
                Effect::Surface { radius: 100, threshold: 100.0 },
                Effect::ReduceNoise { radius: 200, strength: 1.0 },
                Effect::Sharpen { amount: 10.0, threshold: 0.0 },
                Effect::Straighten { angle: 30.0, how: Sampling::Bicubic },
                Effect::Straighten { angle: -45.0, how: Sampling::Nearest },
                Effect::Bulge { amount: -3.0, center: (0.5, 0.0), edge: Edge::Mirror },
                Effect::Crystalize { size: 3, seed: 1 },
                Effect::Dents { scale: 200.0, refraction: 200.0, detail: 50.0, turbulence: 100.0, angle: 9.0, seed: 1 },
                Effect::FrostedGlass { far: 200.0, near: 0.0, diffusion: 3.0, smoothness: 8, seed: 1 },
                Effect::Morphology { width: 100, height: 7, erode: false },
                Effect::Morphology { width: 100, height: 7, erode: true },
                Effect::Pixelate { size: 250, down: Shrink::Nearest, up: Sampling::Bicubic },
                Effect::Pixelate { size: 4, down: Shrink::Bicubic, up: Sampling::Bilinear },
                Effect::Pixelate { size: 5, down: Shrink::Bilinear, up: Sampling::Nearest },
                Effect::PolarInversion { amount: -8.0, center: C, edge: Edge::Wrap },
                Effect::Spherize { amount: -100.0, radius: 80.0, center: C, edge: Edge::Clamp },
                Effect::TileReflection { angle: 30.0, size: 2.0, curvature: 200.0, center: C, edge: Edge::Mirror },
                Effect::Twist { amount: 200.0, size: 2.0, center: C },
                Effect::RotateZoom(RotateZoom { angle: 33.0, zoom: 0.3, quality: 3, tiling: Edge::Wrap, ..Default::default() }),
                Effect::RotateZoom(RotateZoom { angle: -70.0, zoom: 5.0, tiling: Edge::Mirror, sampling: Sampling::Nearest, ..Default::default() }),
            ] {
                let to = run(&d, &e).to_pixels();
                assert!(to.iter().all(|p| (0..4).all(|k| p[k].abs_diff([200, 120, 33, 255][k]) <= 1)), "{w} x {h}: {e:?} {:?}", to[0]);
            }
            // Those that look past the edge find nothing there; the color is what it was all the same.
            for e in all().into_iter().filter(|e| e.name().ends_with("Blur")) {
                let to = run(&d, &e).to_pixels();
                assert!(to.iter().all(|p| p[3] < 60 || (0..3).all(|k| p[k].abs_diff([200, 120, 33][k]) <= 4)), "{w} x {h}: {e:?}");
            }
        }
    }

    #[test]
    fn only_the_selection() {
        let mut d = busy(400, 300);
        let edge = vec![pt(100.0, 100.0), pt(300.5, 100.0), pt(300.5, 200.0), pt(100.0, 200.0)];
        d.selection = Selection::new(vec![edge], d.bounds(), true).map(Arc::new);
        for e in all() {
            let (to, was) = (run(&d, &e), &d.layer().px);
            let inside = Rect::new(100, 100, 301, 200);
            let mut changed = (0..300).flat_map(|y| (0..400).map(move |x| (x, y))).filter(|&(x, y)| to.get(x, y) != was.get(x, y)).peekable();
            assert!(changed.peek().is_some() && changed.all(|(x, y)| inside.contains(x, y)), "{e:?}");
        }
        // What is round it is blurred in, though.
        let mut d = doc(400, 300, |x, _| if x < 100 { [255; 4] } else { [0, 0, 0, 255] });
        let edge = vec![pt(100.0, 100.0), pt(300.0, 100.0), pt(300.0, 200.0), pt(100.0, 200.0)];
        d.selection = Selection::new(vec![edge], d.bounds(), true).map(Arc::new);
        let to = run(&d, &Effect::Gaussian { radius: 12.0, boost: 0.0 });
        assert!(to.get(100, 150)[0] > 150 && to.get(99, 150) == [255; 4] && to.get(250, 150) == [0, 0, 0, 255]);
    }

    /// A wide blur is made of fewer pixels, and nobody may see where that begins.
    #[test]
    fn as_few_as_it_takes() {
        let d = busy(700, 500);
        let s = Subject::of(&d);
        let full = |by: Around| {
            let light = Light::plain();
            let far = by.far();
            let a = d.bounds().grow(far);
            let mut v = Rows::new(vec![V4::default(); (a.w() * a.h()) as usize], a.w() as usize, true);
            gather(s.before(), a, &light, &mut v.v);
            by.run(&mut v);
            move |x: i32, y: i32| light.store(v.v[((y + far) * a.w() + x + far) as usize])
        };
        for (n, by) in [Around::Bell(11.0), Around::Bell(45.0), Around::Square(70.0), Around::Circle(50.0)].into_iter().enumerate() {
            assert!(by.shrink() > 1);
            let (few, full) = (s.soft(&Stop::default(), &Light::plain(), by, |l, v, _| l.store(v)), full(by));
            for (x, y) in (0..700).step_by(7).flat_map(|x| (0..500).step_by(7).map(move |y| (x, y))) {
                let (a, b) = (few.get(x, y), full(x, y));
                let off = (0..4).map(|k| (a[k] as i32 * if k < 3 { a[3] as i32 } else { 255 } - b[k] as i32 * if k < 3 { b[3] as i32 } else { 255 }).abs() / 255).max().unwrap();
                assert!(off <= 4, "{n} {x}, {y}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn where_they_go() {
        // A white dot on black.
        let dot = |x: i32, y: i32| doc(201, 201, move |a, b| if (a - x).abs() <= 1 && (b - y).abs() <= 1 { [255; 4] } else { [0, 0, 0, 255] });
        let lit = |r: &Raster, x: i32, y: i32| r.get(x, y)[0] > 20;
        let d = dot(100, 100);
        // 0 is right and 90 is up, as on the dial.
        let to = run(&d, &Effect::Fragment { count: 1, distance: 30.0, rotation: 90.0 });
        assert!(lit(&to, 100, 70) && !lit(&to, 100, 100));
        let to = run(&d, &Effect::Motion { angle: 0.0, distance: 20.0, centered: false, edge: Edge::Clamp });
        assert!(lit(&to, 110, 100) && !lit(&to, 90, 100) && !lit(&to, 100, 90));
        let to = run(&d, &Effect::Motion { angle: 90.0, distance: 20.0, centered: true, edge: Edge::Clamp });
        assert!(lit(&to, 100, 110) && lit(&to, 100, 90) && !lit(&to, 110, 100));
        // Turning: along the circle. Zoom: away from the middle, and the middle itself stays.
        let to = run(&dot(150, 100), &Effect::Radial { angle: 10.0, center: C });
        assert!(lit(&to, 150, 95) && lit(&to, 150, 105) && !lit(&to, 157, 100) && !lit(&to, 143, 100));
        let to = run(&dot(150, 100), &Effect::Zoom { distance: 1.3, focus: 0.0, center: C });
        assert!(lit(&to, 160, 100) && !lit(&to, 140, 100) && !lit(&to, 150, 95), "{:?}", to.get(160, 100));
        assert_eq!(run(&d, &Effect::Zoom { distance: 1.3, focus: 0.0, center: C }).get(100, 100), [255; 4]);
        // The same round another place.
        let to = run(&dot(150, 100), &Effect::Zoom { distance: 1.3, focus: 0.0, center: (1.0, 0.0) });
        assert!(lit(&to, 140, 100) && !lit(&to, 160, 100));
    }

    #[test]
    fn a_shadow() {
        let d = doc(200, 200, |x, y| if (50..100).contains(&x) && (50..100).contains(&y) { [10, 200, 30, 255] } else { [0; 4] });
        let set = |only| Effect::DropShadow { radius: 0.0, distance: 20.0, angle: -90.0, opacity: 0.5, color: [255, 0, 0], only };
        let to = run(&d, &set(false));
        // Down is -90.
        assert_eq!([(75, 60), (75, 110), (75, 119), (75, 121), (75, 49)].map(|(x, y)| to.get(x, y)), [[10, 200, 30, 255], [255, 0, 0, 128], [255, 0, 0, 128], [0; 4], [0; 4]]);
        let to = run(&d, &set(true));
        assert_eq!([(75, 60), (75, 75), (75, 119)].map(|(x, y)| to.get(x, y)), [[0; 4], [255, 0, 0, 128], [255, 0, 0, 128]]);
        // Soft, it fades out evenly: half as strong where its edge was.
        let to = run(&d, &Effect::DropShadow { radius: 12.0, distance: 0.0, angle: 0.0, opacity: 1.0, color: [0; 3], only: true });
        assert!((to.get(49, 75)[3] as i32 + to.get(50, 75)[3] as i32 - 255).abs() <= 2);
    }

    #[test]
    fn photos() {
        // Only what is as red as a pupil.
        let d = doc(3, 1, |x, _| [[200, 40, 50, 255], [220, 170, 150, 255], [60, 60, 60, 255]][x as usize]);
        let to = run(&d, &Effect::RedEye(5.0)).to_pixels();
        assert_eq!(to, [[45, 40, 50, 255], [219, 170, 150, 255], [60, 60, 60, 255]]);
        // The middle stays, beyond the radius it is black; the strength is how much of that shows.
        let d = doc(301, 201, |_, _| [200, 100, 50, 255]);
        let to = run(&d, &Effect::Vignette { center: C, radius: 0.4, strength: 1.0 });
        assert_eq!((to.get(150, 100), to.get(150 + 121, 100)), ([200, 100, 50, 255], [0, 0, 0, 255]));
        let to = run(&d, &Effect::Vignette { center: (-1.0, -1.0), radius: 0.4, strength: 0.0001 });
        assert_eq!((to.get(0, 0), to.get(300, 200)), ([200, 100, 50, 255], [200, 100, 50, 255]));
        // An edge gets harder, what is even stays.
        let d = doc(20, 20, |x, _| if x < 10 { [100, 100, 100, 255] } else { [120, 120, 120, 255] });
        let to = run(&d, &Effect::Sharpen { amount: 1.0, threshold: 0.0 });
        assert_eq!([5, 9, 10, 15].map(|x| to.get(x, 10)[0]), [100, 93, 128, 120]);
        assert_eq!(run(&d, &Effect::Sharpen { amount: 1.0, threshold: 0.1 }).to_pixels(), d.layer().px.to_pixels());
        // Straightened the way the sign says: a minus turns it clockwise.
        let d = doc(300, 200, |_, y| if y < 100 { [0, 0, 0, 255] } else { [255; 4] });
        let to = run(&d, &Effect::Straighten { angle: -10.0, how: Sampling::Bilinear });
        assert_eq!((to.get(20, 100)[0], to.get(280, 100)[0]), (255, 0));
        assert!(to.to_pixels().iter().all(|p| p[3] == 255));
    }

    #[test]
    fn small_pictures() {
        let mut d = busy(300, 200);
        let (w, h, px) = Subject::of(&d).thumb(60);
        assert_eq!((w, h, px.len()), (60, 40, 2400));
        assert_eq!(px[2 * 60 + 10], [230, 20, 30, 255]);
        let edge = vec![pt(40.0, 0.0), pt(80.0, 0.0), pt(80.0, 10.0), pt(40.0, 10.0)];
        d.selection = Selection::new(vec![edge], d.bounds(), true).map(Arc::new);
        let (w, h, px) = Subject::of(&d).thumb(60);
        assert!((w, h) == (40, 10) && px.iter().all(|p| *p == [230, 20, 30, 255]));
        assert_eq!(Subject::of(&doc(1, 3000, |_, _| [9, 9, 9, 255])).thumb(60).2, [[9, 9, 9, 255]; 60]);
    }

    #[test]
    fn noise() {
        let d = doc(400, 400, |_, _| [128, 128, 128, 255]);
        let of = |saturation, coverage, seed| run(&d, &Effect::AddNoise { intensity: 20.0, saturation, coverage, seed }).to_pixels();
        let (a, b) = (of(100.0, 100.0, 1), of(100.0, 100.0, 2));
        assert!(a == of(100.0, 100.0, 1) && a != b);
        let n = a.len() as f64;
        for k in 0..3 {
            let mean = a.iter().map(|p| p[k] as f64).sum::<f64>() / n;
            let off = (a.iter().map(|p| (p[k] as f64 - mean).powi(2)).sum::<f64>() / n).sqrt();
            assert!((mean - 128.0).abs() < 0.3 && (off - 20.0).abs() < 0.3, "{mean} {off}");
        }
        // Next to each other they have nothing to do with each other.
        let same = a.windows(2).map(|p| (p[0][1] as f64 - 128.0) * (p[1][1] as f64 - 128.0)).sum::<f64>() / n / 400.0;
        assert!(same.abs() < 0.02, "{same}");
        assert!(of(0.0, 100.0, 1).iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        let hit = of(100.0, 25.0, 1).iter().filter(|p| **p != [128, 128, 128, 255]).count() as f64 / n;
        assert!((hit - 0.25).abs() < 0.01, "{hit}");
    }
}
