//! Thousands of things done in no sensible order. Nothing may crash, what the window is told to
//! draw again must be all that changed, and every step must come back as it was, both ways.
//! `ROUNDS=5000 cargo test --release --test anything` for longer, `SEED=…` for one round.

use std::{cell::Cell, hash::{DefaultHasher, Hash, Hasher}, sync::{Arc, LazyLock}};
use thrivepaint_core::{
    Px,
    adjust::{Adjust, Curves, Level, Points},
    blend::BlendMode,
    brush::Tip,
    document::{Document, Layer},
    effect::{Cut, Dabs, Dot, Edge, Effect, Fractal, Glass, Halftone, Linocut, Matrix, Mosaic, Pattern, Reduce, Shrink, Stop, Tiling, Waveform, Waves},
    editor::{Button, DrawMode, Editor, Options, Shape, Tool},
    geom::{Mods, Pt, Rect, pt},
    gradient,
    model::{self, sculpt, see::Style, shape::{How, Kind, Move, Op, Plane, Side, Way}, Detail, Figure, Group, Keep, Looks, Solid, Up},
    open::{Curve, Stamp, Text},
    ops::Turn,
    pattern::Fill,
    raster::Raster,
    selection::Combine,
    shapes::ShapeKind,
    stroke::{Cap, Dash},
    transform::Sampling,
};

thread_local! {
    /// What was drawn again in the middle of something already.
    static EARLIER: Cell<Rect> = const { Cell::new(Rect::EMPTY) };
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 20
    }
    fn below(&mut self, n: usize) -> usize {
        (self.roll() % n as u64) as usize
    }
    fn one(&mut self, in_: usize) -> bool {
        self.below(in_) == 0
    }
    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
    /// Whole and half pixels mostly, and now and then any place between.
    fn num(&mut self, lo: f64, hi: f64) -> f64 {
        let x = lo + (hi - lo) * (self.roll() % 100_000) as f64 / 100_000.0;
        if self.one(3) { x } else { (x * 2.0).round() / 2.0 }
    }
    fn px(&mut self) -> Px {
        let a = self.of(&[0, 1, 90, 200, 255, 255, 255]);
        [self.below(256) as u8, self.below(256) as u8, self.below(256) as u8, a]
    }
    fn mods(&mut self) -> Mods {
        Mods { shift: self.one(4), ctrl: self.one(5), alt: self.one(5) }
    }
    fn button(&mut self) -> Button {
        if self.one(4) { Button::Right } else { Button::Left }
    }
}

fn change(o: &mut Options, d: &mut Dice) {
    match d.below(34) {
        32 => (o.sculpt.kind, o.sculpt.width) = (d.of(&sculpt::Kind::ALL), d.of(&[1.0, 20.0, 60.0, 400.0])),
        33 => (o.sculpt.strength, o.sculpt.within) = (d.num(0.0, 1.0), d.of(&[None, None, Some(0.001), Some(0.5), Some(100.0)])),
        25 => o.carve.choose(d.of(&Kind::ALL[..8])),
        26 => o.carve.resize(d.below(3), d.of(&[0.01, 0.5, 2.0, 2.0, 5.0, 400.0])),
        27 => (o.carve.how, o.carve.through) = (d.of(&[How::Join, How::CutOut, How::Common]), d.one(2)),
        28 => (o.carve.way, o.carve.turn) = (d.of(&[Way::Surface, Way::Up, Way::Me]), d.num(-180.0, 180.0)),
        29 => (o.carve.primary, o.carve.extra) = (d.one(2), std::array::from_fn(|_| d.num(0.0, 8.0))),
        30 => (o.carve.plane, o.carve.keep) = (d.of(&[Plane::Drawn, Plane::Drawn, Plane::Level, Plane::Sides, Plane::Front]), d.of(&[Side::Both, Side::Upper, Side::Lower])),
        31 => (o.carve.at, o.carve.apart) = (d.num(-2.0, 15.0), d.of(&[0.0, 1.0, 30.0])),
        0 => o.primary = d.px(),
        1 => o.secondary = d.px(),
        2 => o.tip = Tip { size: d.of(&[0.5, 1.0, 2.0, 7.25, 30.0, 180.0]), hardness: d.num(0.0, 1.0), spacing: d.of(&[0.01, 0.15, 1.0, 5.0]), smooth: !d.one(3), spline: !d.one(3) },
        3 => o.blend = if d.one(4) { None } else { Some(d.of(&BlendMode::ALL)) },
        4 => o.combine = d.of(&Combine::ALL),
        5 => o.smooth_selection = !o.smooth_selection,
        6 => o.size = d.of(&[Shape::Any, Shape::Ratio(3.0, 2.0), Shape::Size(40.0, 25.0)]),
        7 => (o.sampling, o.gamma) = (d.of(&Sampling::ALL), d.one(2)),
        8 => o.pick_all = !o.pick_all,
        9 => o.shape = d.of(&ShapeKind::all().collect::<Vec<_>>()),
        10 => o.draw = d.of(&[DrawMode::Outline, DrawMode::Filled, DrawMode::Both]),
        11 => o.corner = d.num(0.0, 200.0),
        12 => o.dash = d.of(&Dash::ALL),
        13 => o.caps = (d.of(&Cap::ALL), d.of(&Cap::ALL)),
        14 => o.curve = d.of(&Curve::ALL),
        15 => o.fill = d.of(&Fill::all().collect::<Vec<_>>()),
        16 => o.tolerance = d.of(&[0.0, 0.01, 0.3, 0.5, 1.0]),
        17 => (o.global, o.straight) = (d.one(2), d.one(2)),
        18 => o.gradient = d.of(&gradient::Kind::ALL),
        19 => o.repeat = d.of(&gradient::Repeat::ALL),
        20 => o.fade = !o.fade,
        21 => o.model.style = Style { color: d.px(), own_colors: d.one(2), smooth: d.one(2), outline: d.of(&[0.0, 0.0, 1.5, 20.0]) },
        22 => o.model.perspective = !o.model.perspective,
        23 => o.edge = d.of(&[0.0, 30.0, 30.0, 95.0, 180.0]),
        _ => o.recolor_second = !o.recolor_second,
    }
}

/// Somewhere on the picture or not far beside it, or right on one of the handles.
fn place(e: &Editor, t: Tool, d: &mut Dice) -> Pt {
    if d.one(2) {
        if let Some(open) = e.open() {
            let nubs = open.item.nubs();
            let to = if nubs.is_empty() || d.one(3) { open.item.handle(4.0) } else { nubs[d.below(nubs.len())] };
            // Some can't be pulled from everywhere.
            if to.x.is_finite() {
                return to;
            }
        }
        if let Some(f) = e.frame(t) {
            return if d.one(4) { f.pivot_at() } else { f.nub(d.below(3) as i8 - 1, d.below(3) as i8 - 1) };
        }
    }
    pt(d.num(-40.0, e.doc.w as f64 + 40.0), d.num(-40.0, e.doc.h as f64 + 40.0))
}

fn words(t: &Text, d: &mut Dice) -> Text {
    let mut t = t.clone();
    t.words = if d.one(5) { String::new() } else { format!("{}a", t.words) };
    let (w, h) = (t.words.len() as i32 * 9, 14);
    t.stamp = Arc::new(Stamp { x: d.below(9) as i32 - 4, y: -7, w, px: (0..w * h).map(|i| [i as u8, 0, 90, (i * 7) as u8]).collect() });
    t.caret = t.words.len();
    t
}

fn points(d: &mut Dice) -> Points {
    let mut p: Points = (0..d.below(6)).map(|_| (d.below(256) as u8, d.below(256) as u8)).collect();
    p.sort();
    p.dedup_by_key(|p| p.0);
    p
}

fn adjustment(d: &mut Dice) -> Adjust {
    let mut to = |lo: f64, hi: f64| if d.one(5) { hi as f32 } else { d.num(lo, hi) as f32 };
    let (a, b, c) = (to(-100.0, 100.0), to(-100.0, 100.0), to(-100.0, 100.0));
    match d.below(13) {
        0 => Adjust::AutoLevel,
        1 => Adjust::BlackAndWhite,
        2 => Adjust::BrightnessContrast { brightness: a, contrast: b },
        3 => Adjust::Curves(if d.one(2) { Curves::Luminosity(points(d)) } else { Curves::Rgb([points(d), points(d), points(d)]) }),
        4 => Adjust::Exposure(a * 2.0),
        5 => Adjust::HighlightsShadows { highlights: a, shadows: b, clarity: c, radius: d.of(&[0.0, 0.3, 1.25, 8.0, 40.0]) },
        6 => Adjust::HueSaturation { hue: a * 1.8, saturation: b + 100.0, lightness: c },
        7 => Adjust::InvertAlpha,
        8 => Adjust::InvertColors,
        9 => Adjust::Levels(std::array::from_fn(|_| {
            let (lo, out) = (d.below(255), d.below(256));
            Level { from: (lo as u8, (lo + 1 + d.below(255 - lo)) as u8), gamma: d.num(0.1, 10.0) as f32, to: (out as u8, (out + d.below(256 - out)) as u8) }
        })),
        10 => Adjust::Posterize(std::array::from_fn(|_| d.of(&[0, 2, 3, 16, 64]))),
        11 => Adjust::Sepia(a.abs()),
        _ => Adjust::TemperatureTint { temperature: a, tint: b },
    }
}

fn effect(d: &mut Dice) -> Effect {
    // As wide as the windows allow, but mostly not.
    let far = |d: &mut Dice, most: f64| if d.one(6) { most as f32 } else { d.num(0.0, most / 12.0) as f32 };
    let (angle, boost, share) = (d.num(-180.0, 180.0) as f32, d.num(-1.0, 2.0) as f32, d.num(0.0, 1.0) as f32);
    let center = if d.one(3) { (0.0, 0.0) } else { (d.num(-1.0, 1.0) as f32, d.num(-1.0, 1.0) as f32) };
    let seed = d.below(1 << 30) as u32;
    let lay = if d.one(3) { None } else { Some(d.of(&BlendMode::ALL)) };
    match d.below(48) {
        0 => Effect::Bokeh { radius: far(d, 300.0), boost },
        1 => Effect::Fragment { count: 2 + d.below(49) as u32, distance: far(d, 400.0), rotation: angle },
        2 => Effect::Gaussian { radius: far(d, 300.0), boost },
        3 => Effect::Median { radius: d.below(40) as i32, percentile: share * 100.0 },
        4 => Effect::Motion { angle, distance: far(d, 500.0), centered: d.one(2), edge: d.of(&Edge::ALL) },
        5 => Effect::Radial { angle: far(d, 180.0), center },
        6 => Effect::Sketch { radius: far(d, 640.0), percentile: share * 100.0, smoothness: 1 + d.below(20) as u32 },
        7 => Effect::Square { radius: far(d, 300.0), boost },
        8 => Effect::Surface { radius: 1 + d.below(30) as i32, threshold: 1.0 + far(d, 99.0) },
        9 => Effect::Zoom { distance: 1.0 + far(d, 3.5), focus: share * 6.0, center },
        10 => Effect::AddNoise { intensity: far(d, 100.0), saturation: share * 400.0, coverage: share * 100.0, seed: d.below(1 << 30) as u32 },
        11 => Effect::ReduceNoise { radius: d.below(50) as i32, strength: share },
        12 => Effect::DropShadow { radius: far(d, 300.0), distance: far(d, 100.0), angle, opacity: share, color: [d.below(256) as u8, 0, 9], only: d.one(4) },
        13 => Effect::Glow { radius: 1.0 + far(d, 19.0), brightness: angle / 1.8, contrast: share * 100.0 },
        14 => Effect::RedEye(share * 5.0),
        15 => Effect::Sharpen { amount: far(d, 10.0), threshold: share },
        16 => Effect::SoftenPortrait { softness: share * 10.0, lighting: angle / 9.0, warmth: share * 20.0 },
        17 => Effect::Straighten { angle: angle / 4.0, how: d.of(&Sampling::ALL) },
        18 => Effect::Vignette { center, radius: 0.1 + far(d, 3.9), strength: share },
        19 => Effect::Bulge { amount: boost * 2.0 - 1.0, center, edge: d.of(&Edge::ALL) },
        20 => Effect::Crystalize { size: 2 + far(d, 248.0) as i32, seed },
        21 => Effect::Dents { scale: 1.0 + far(d, 199.0), refraction: far(d, 200.0), detail: share * 100.0, turbulence: far(d, 100.0), angle, seed },
        22 => Effect::FrostedGlass { far: far(d, 200.0), near: far(d, 200.0), diffusion: share * 3.0, smoothness: 1 + d.below(8) as u32, seed },
        23 => Effect::Morphology { width: 1 + far(d, 99.0) as i32, height: 1 + far(d, 99.0) as i32, erode: d.one(2) },
        24 => Effect::Pixelate { size: 2 + far(d, 248.0) as i32, down: d.of(&Shrink::ALL), up: d.of(&[Sampling::Nearest, Sampling::Bilinear, Sampling::Bicubic]) },
        25 => Effect::PolarInversion { amount: angle / 22.5, center, edge: d.of(&Edge::ALL) },
        26 => Effect::Spherize { amount: angle / 1.8, radius: share * 100.0, center, edge: d.of(&Edge::ALL) },
        27 => Effect::TileReflection { angle, size: 2.0 + far(d, 248.0), curvature: boost * 133.0 - 66.0, center, edge: d.of(&Edge::ALL) },
        28 => Effect::Twist { amount: boost * 133.0 - 66.0, size: 0.01 + far(d, 1.99), center },
        29 => Effect::Waves(Waves {
            pattern: d.of(&Pattern::ALL),
            form: d.of(&Waveform::ALL),
            amplitude: angle / 3.6,
            length: 1.0 + far(d, 199.0),
            lobes: 1.0 + d.below(64) as f32,
            damping: if d.one(2) { 0.0 } else { share * 10.0 },
            angle: boost * 60.0,
            phase: share * 360.0 - 180.0,
            center,
            edge: d.of(&Edge::ALL),
        }),
        30 => Effect::Clouds { scale: 2.0 + far(d, 998.0), roughness: share, seed, colors: [d.px(), d.px()], lay },
        31 => Effect::Fractal { kind: Fractal::Julia, factor: 1.0 + far(d, 9.0), zoom: 0.1 + far(d, 49.9), angle, lay },
        32 => Effect::Fractal { kind: Fractal::Mandelbrot { invert: d.one(2) }, factor: 1.0 + far(d, 9.0), zoom: far(d, 100.0), angle, lay },
        33 => Effect::Turbulence { octaves: 1 + d.below(15) as u32, period: 1.0 + far(d, 999.0), sum: d.one(2), seed, lay },
        34 => Effect::EdgeDetect { strength: share, blurring: if d.one(2) { 0.0 } else { far(d, 10.0) }, prewitt: d.one(2), overlay: d.one(2) },
        35 => Effect::Emboss(angle),
        36 => Effect::Halftone(Halftone { pattern: d.of(&Dot::ALL), mono: d.one(2), size: 2.0 + far(d, 198.0), angle, black: share * 100.0, softness: if d.one(2) { 0.0 } else { share * 100.0 } }),
        37 => Effect::Outline { thickness: 1 + far(d, 99.0) as i32, intensity: share * 100.0 },
        38 => Effect::Relief(angle),
        39 => Effect::InkSketch { outline: boost * 33.0 + 33.0, coloring: share * 100.0 },
        40 => Effect::Linocut(Linocut { lines: d.of(&Cut::ALL), angle, spacing: 2.0 + far(d, 62.0), contrast: share * 5.0, gamma: 0.1 + far(d, 4.9), roughness: d.below(101) as f32, ink: [d.below(256) as u8, 0, 9], paper: [255, d.below(256) as u8, 200], seed }),
        41 => Effect::Mosaic(Mosaic {
            shape: d.of(&Tiling::ALL),
            size: 4.0 + far(d, 196.0),
            bevel: if d.one(3) { 0.0 } else { share * 100.0 },
            grout: far(d, 100.0),
            color: [d.below(256) as u8, 0, 9],
            middle: d.one(2),
            light: angle,
            lightness: if d.one(2) { 0.0 } else { d.below(101) as f32 },
            shift: if d.one(2) { 0.0 } else { d.below(101) as f32 },
            anchor: center,
            seed,
        }),
        42 => Effect::OilPainting { brush: 1 + d.below(8) as i32, coarseness: 3 + d.below(253) as i32 },
        43 => Effect::PencilSketch { tip: 1.0 + far(d, 19.0), range: share * 40.0 - 20.0 },
        44 => Effect::Pointillism(Dabs { size: 2.0 + far(d, 62.0), fill: 10.0 + far(d, 190.0), tone: share * 100.0, scatter: d.below(101) as f32, hues: d.below(101) as f32, ground: d.px(), seed }),
        45 => Effect::StainedGlass(Glass { size: 2.0 + far(d, 198.0), middle: d.one(2), border: far(d, 100.0), bevel: if d.one(3) { 0.0 } else { share * 100.0 }, light: angle, color: [d.below(256) as u8, 0, 9], seed }),
        46 => Effect::OrderedDither { matrix: d.of(&Matrix::ALL), levels: 2 + d.below(31) as u32, strength: share * 100.0, seed },
        _ => Effect::Quantize { how: d.of(&Reduce::ALL), colors: 2 + far(d, 254.0) as u32, level: d.below(9) as u32, threshold: d.below(256) as u8 },
    }
}

/// A small model: two colored wedges that don't touch, each a part of its own.
fn wedges() -> Arc<Solid> {
    static IT: LazyLock<Arc<Solid>> = LazyLock::new(|| {
        let path = std::env::temp_dir().join(format!("thrivepaint-wedges-{}.obj", std::process::id()));
        let one = |x: f32, c: &str, n: u32| {
            let p = [[0.0, 0.0, 0.0], [9.0, 0.0, 0.0], [0.0, 5.0, 0.0], [0.0, 0.0, 14.0]].map(|p| format!("v {} {} {} {c}\n", p[0] + x, p[1], p[2])).concat();
            let f = [[1, 3, 2], [1, 2, 4], [1, 4, 3], [2, 3, 4]].map(|f| format!("f {} {} {}\n", f[0] + n, f[1] + n, f[2] + n)).concat();
            p + &f
        };
        std::fs::write(&path, one(0.0, "0.9 0.1 0.1", 0) + &one(12.0, "0.1 0.2 0.9", 4)).unwrap();
        let mut s = model::open(&path, &Stop::default()).unwrap();
        std::fs::remove_file(&path).unwrap();
        // This kind of file doesn't say what its parts are.
        s.groups = [0..4, 4..8].map(|faces| Group { name: String::new(), faces }).into();
        assert!(s.triangles() == 8 && s.colored());
        Arc::new(s)
    });
    IT.clone()
}

/// What the window does beside all this: it draws a model that doesn't look yet as it should, or makes
/// one ready to be painted on.
fn draw_one(e: &mut Editor, detail: Detail, late: impl FnOnce(&mut Editor)) {
    let Some((i, f)) = e.wanted().map(|(i, f)| (i, f.clone())) else { return };
    if let Some(x) = f.draw((e.doc.w, e.doc.h), detail, &Stop::default()) {
        late(e);
        e.show_drawn(i, x);
    }
}

fn act(e: &mut Editor, t: &mut Tool, o: &mut Options, d: &mut Dice) -> String {
    match d.below(63) {
        0..=13 => {
            if d.one(2) {
                *t = d.of(&Tool::ALL);
                e.put_down();
            }
            let (p, b, m, reach) = (place(e, *t, d), d.button(), d.mods(), d.of(&[0.1, 4.0, 12.0]));
            let hold = e.open().is_some_and(|x| x.hold(p, b, reach).is_some());
            if *t == Tool::Text && !hold {
                e.begin_text(pt(p.x.floor(), p.y.floor()), o);
                return format!("text at {p:?}");
            }
            e.press(*t, o, p, b, m, reach);
            let n = d.of(&[0, 1, 1, 3, 8]);
            let mut q = p;
            for _ in 0..n {
                q = if d.one(6) { place(e, *t, d) } else { pt(q.x + d.num(-30.0, 30.0), q.y + d.num(-30.0, 30.0)) };
                if d.one(2) {
                    let how = if d.one(3) { Detail::Fine } else { Detail::Rough(d.num(0.02, 3.0)) };
                    draw_one(e, how, |_| {});
                }
                let m = d.mods();
                e.drag(o, q, m, d.one(8));
            }
            if d.one(8) { e.cancel(*t) } else { e.release(o) }
            format!("{t:?} {b:?} {p:?} to {q:?} in {n}, {m:?}, reach {reach}")
        }
        14..=19 => {
            change(o, d);
            e.selection_quality(o.smooth_selection);
            e.tune(o);
            "an option".into()
        }
        20..=21 => {
            if let Some(now) = e.text().cloned() {
                e.set_text(words(&now, d), o, d.one(2));
            }
            "typing".into()
        }
        22 => {
            let by = d.of(&[1.0, 10.0]);
            e.nudge(*t, o, by, -by);
            "arrow key".into()
        }
        23..=25 => {
            e.undo(*t);
            "undo".into()
        }
        26 => {
            e.redo(*t);
            "redo".into()
        }
        27 => {
            let to = d.below(e.history.steps().len());
            e.go_to(to, *t);
            format!("to step {to}")
        }
        28 => {
            e.put_down();
            "finish".into()
        }
        29 => {
            let how = d.below(5);
            match how {
                0 => e.select_all(),
                1 => e.deselect(),
                2 => e.invert_selection(),
                3 => e.erase_selection(),
                _ => e.fill_selection(d.px()),
            }
            format!("selection {how}")
        }
        30 => {
            let (w, h, px) = if d.one(2) { e.copy(d.one(2)) } else { e.cut() };
            let view = e.doc.bounds();
            if w * h > 0 {
                if d.one(3) { e.paste_layer(w, h, px, view) } else { e.paste(w, h, px, view) }
                *t = Tool::MovePixels;
            }
            "copy or cut, and paste".into()
        }
        31..=33 => {
            let (n, how) = (e.doc.layers.len(), d.below(11));
            match how {
                0 | 1 if n < 5 => e.add_layer(),
                2 if n < 5 => e.duplicate_layer(),
                3 if n > 1 => e.delete_layer(),
                4 if e.doc.active > 0 => e.merge_down(),
                5 => e.move_layer(d.below(n), d.below(n)),
                6 => {
                    let i = d.below(n);
                    let (seen, strong, mode) = (!d.one(4), d.below(256) as u8, d.of(&BlendMode::ALL));
                    e.set_layer(i, "Layer Properties", |l| (l.visible, l.opacity, l.mode) = (seen, strong, mode));
                }
                7 if n < 4 => {
                    let some = (0..1 + d.below(2)).map(|_| {
                        let (w, h, p) = (1 + d.below(240) as u32, 1 + d.below(200) as u32, d.px());
                        Layer::new("from a file", Raster::from_pixels(w, h, &vec![p; (w * h) as usize]))
                    }).collect();
                    e.import(some);
                }
                8 | 9 => drop(e.paint_below()),
                10 if d.one(2) => drop(e.flatten_model()),
                _ => e.set_active(d.below(n)),
            }
            format!("layers {how}")
        }
        34 => {
            let how = d.of(&[Turn::FlipAcross, Turn::FlipDown, Turn::Right, Turn::Left, Turn::Half]);
            if d.one(2) && matches!(how, Turn::FlipAcross | Turn::FlipDown) { e.turn_layer(how) } else { e.turn(how) }
            format!("{how:?}")
        }
        35 => {
            let (w, h) = (20 + d.below(220) as u32, 20 + d.below(200) as u32);
            match d.below(4) {
                0 => e.resize(w, h, 96.0, d.of(&Sampling::ALL), d.one(2)),
                1 => e.canvas_size(w, h, 96.0, (d.below(3) as u8, d.below(3) as u8), d.px()),
                2 => e.crop(),
                _ => e.flatten(),
            }
            "size".into()
        }
        36 => {
            let (a, s) = (effect(d), e.subject());
            let px = s.affected(&a, &Stop::default()).unwrap();
            e.try_pixels(px.clone());
            match d.below(3) {
                0 => e.stop_trying(),
                _ => e.set_pixels(a.name(), px),
            }
            format!("{a:?}")
        }
        37 => {
            let a = adjustment(d);
            let s = e.colors();
            e.try_colors(s.with(&a));
            match d.below(3) {
                0 => e.stop_trying(),
                1 => {
                    e.stop_trying();
                    e.adjust(&a);
                }
                _ => {
                    let b = adjustment(d);
                    e.set_colors(&b, s.with(&b));
                }
            }
            format!("{a:?}")
        }
        38..=39 => {
            if e.doc.layers.len() < 5 {
                e.add_model("a model".into(), Figure::new(wedges(), (e.doc.w, e.doc.h), o.model));
                *t = Tool::Model;
            }
            "a model".into()
        }
        40..=41 => {
            e.pick_up();
            let (how, join) = (d.below(5), d.one(2));
            let (a, b, c) = (d.num(-400.0, 400.0) as f32, d.num(-95.0, 95.0) as f32, d.num(-180.0, 180.0) as f32);
            let (size, group) = ((e.doc.w, e.doc.h), d.of(&[None, Some(0), Some(1), Some(9)]));
            e.pose("Turn 3D Model", join, |f| match how {
                0 | 1 => f.look_from(a, b, c),
                2 => f.choose(group),
                3 => f.fit(size),
                _ => f.pose.up = if f.pose.up == Up::Y { Up::Z } else { Up::Y },
            });
            format!("a model {how}")
        }
        42..=43 => {
            let (fine, mut what) = (d.one(2), String::new());
            // Something else may have been done by the time it is drawn.
            let late = d.one(3);
            let seed = d.roll();
            draw_one(e, if fine { Detail::Fine } else { Detail::Rough(1.0) }, |e| {
                if late {
                    what = act(e, t, o, &mut Dice(seed | 1));
                }
            });
            format!("drawn, fine {fine}, after {what:?}")
        }
        44 => {
            let (p, all) = (place(e, *t, d), d.one(2));
            let c = e.pick(p, o, all);
            c.into_iter().for_each(|c| o.primary = c);
            format!("picked {c:?}")
        }
        45 => {
            e.put_down();
            let Some((_, f)) = e.model().map(|(i, f)| (i, f.clone())) else { return "nothing to save".into() };
            let kind = d.of(&model::Kind::SAVES);
            let keep = Keep { colors: !d.one(4), whole: d.one(2), filaments: 1 + d.below(16) as u8, texture: d.of(&[256, 1024]), up: d.of(&[Up::Y, Up::Z]) };
            let w = match f.write(kind, "it", "0", &keep, &Stop::default()) {
                Ok(w) => w,
                // A small picture can't hold what is painted on any number of them.
                Err(e) if e.contains("too many triangles") && f.solid.triangles() > 2000 => return e,
                Err(e) => panic!("{kind:?}, {keep:?}: {e}"),
            };
            assert_eq!(w.files[0].0, format!("it.{}", kind.endings()[0]));
            // The other programs that read these aren't there in every place where this runs.
            if kind != model::Kind::Gltf {
                let s = w.back(kind, false, &Stop::default()).unwrap();
                assert_eq!(s.triangles(), w.triangles, "{kind:?} {keep:?}");
            }
            if kind == model::Kind::ThreeMf {
                assert!(w.filaments.len() <= keep.filaments as usize);
                w.back(kind, true, &Stop::default()).unwrap();
            }
            format!("saved as {kind:?}, {keep:?}")
        }
        46..=48 => {
            while d.one(2) && e.working().is_some() {
                e.collect();
                std::thread::yield_now();
            }
            format!("the shape of a model, {:?}", e.said())
        }
        49..=50 => {
            if let Some(f) = e.model().map(|m| m.1.clone()) {
                let axis = d.below(3);
                let m = match d.below(3) {
                    0 => Move::turn(std::array::from_fn(|i| (i == axis) as u8 as f64), d.of(&[90.0, 45.0, -10.0])),
                    1 => Move::scale(std::array::from_fn(|_| d.of(&[1.0, 2.0, 0.3]))),
                    _ => Move::scale(std::array::from_fn(|i| if i == axis { -1.0 } else { 1.0 })),
                };
                let op = match d.below(9) {
                    4 => Op::Simplify(d.of(&[0.01, 0.5, 3.0])),
                    0 => Op::Repair,
                    1 => Op::Split,
                    2 => Op::Melt,
                    3 => Op::Drop,
                    _ => Op::Move(m.standing(&f)),
                };
                let what = format!("{op:?}");
                e.reshape("Change 3D Model", op);
                return what;
            }
            "no shape".into()
        }
        51 => {
            if e.doc.layers.len() < 5 && e.solid_from_layer(Looks::default()).is_ok() {
                *t = Tool::Model;
            }
            "a model of a layer".into()
        }
        52..=57 => {
            // Right onto a model, where most of the picture has none.
            let Some((i, f)) = e.model().map(|(i, f)| (i, f.clone())) else { return "no model".into() };
            *t = d.of(&[Tool::Solid, Tool::Solid, Tool::Cut]);
            let at = (0..40).map(|_| place(e, Tool::Pan, d)).find(|p| e.doc.layers[i].px.get(p.x as i32, p.y as i32)[3] > 0);
            let p = at.unwrap_or(f.pose.at);
            e.press(*t, o, p, d.button(), d.mods(), 4.0);
            let mut q = p;
            for _ in 0..d.below(4) {
                q = pt(q.x + d.num(-60.0, 60.0), q.y + d.num(-60.0, 60.0));
                e.drag(o, q, d.mods(), false);
            }
            e.release(o);
            // And changed at once, done or not.
            for _ in 0..d.below(4) {
                let Some(x) = e.open().filter(|x| x.item.tool() == *t) else { break };
                o.take(*t, &x.o);
                if d.one(3) {
                    while e.working().is_some() && !e.collect() {
                        std::thread::yield_now();
                    }
                }
                match d.below(4) {
                    0 => {
                        change(o, d);
                        e.tune(o);
                    }
                    1 => drop(e.nudge(*t, o, 3.0, -2.0)),
                    _ => {
                        let p = place(e, *t, d);
                        e.press(*t, o, p, d.button(), d.mods(), 4.0);
                        e.drag(o, pt(p.x + d.num(-30.0, 30.0), p.y + d.num(-30.0, 30.0)), d.mods(), false);
                        if d.one(6) { e.cancel(*t) } else { e.release(o) }
                    }
                }
            }
            format!("{t:?} on the model, {p:?} to {q:?}")
        }
        58..=60 => {
            let Some((i, f)) = e.model().map(|(i, f)| (i, f.clone())) else { return "no model".into() };
            *t = Tool::Sculpt;
            let at = (0..40).map(|_| place(e, Tool::Pan, d)).find(|p| e.doc.layers[i].px.get(p.x as i32, p.y as i32)[3] > 0);
            let (p, b, m) = (at.unwrap_or(f.pose.at), d.button(), d.mods());
            e.press(*t, o, p, b, m, 4.0);
            let mut q = p;
            let n = d.below(8);
            for _ in 0..n {
                q = pt(q.x + d.num(-25.0, 25.0), q.y + d.num(-25.0, 25.0));
                if d.one(3) {
                    // Only what is looked at has to be drawn again, as the window does it.
                    let was = e.doc.flat();
                    let dirty = e.take_dirty();
                    let now = e.doc.flat();
                    let (a, b) = (was.to_pixels(), now.to_pixels());
                    let w = now.w as usize;
                    assert!((0..a.len()).all(|i| a[i] == b[i] || dirty.contains((i % w) as i32, (i / w) as i32)), "{:?} changed more than {dirty:?}", o.sculpt);
                    EARLIER.set(EARLIER.get().or(dirty));
                }
                if d.one(4) {
                    draw_one(e, Detail::Fine, |_| {});
                }
                e.drag(o, q, d.mods(), false);
            }
            if d.one(8) { e.cancel(*t) } else { e.release(o) }
            format!("{:?} {b:?} on the model, {p:?} to {q:?} in {n}, {m:?}", o.sculpt)
        }
        61 => {
            let all = e.others();
            if !all.is_empty() {
                if let Ok(b) = e.body(all[d.below(all.len())].0) {
                    o.carve.take_body(Arc::new(b));
                }
            }
            "another model".into()
        }
        _ => {
            change(o, d);
            "an option for later".into()
        }
    }
}

type Seen = (u32, u32, Vec<Px>, Option<Vec<Vec<Pt>>>);

fn seen(e: &Editor) -> Seen {
    let flat = e.doc.flat();
    // What colour a pixel has that nobody can see doesn't count.
    let px = flat.to_pixels().into_iter().map(|p| if p[3] == 0 { [0; 4] } else { p }).collect();
    (flat.w, flat.h, px, e.doc.selection.as_ref().map(|s| s.contours().to_vec()))
}

fn sum(s: &Seen) -> u64 {
    let mut h = DefaultHasher::new();
    (s.0, s.1, &s.2).hash(&mut h);
    s.3.iter().flatten().flatten().for_each(|p| (p.x.to_bits(), p.y.to_bits()).hash(&mut h));
    h.finish()
}

fn round(seed: u64) {
    let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut e = Editor::new(Document::new(170, 140, d.px()), "New Image");
    let (mut t, mut o) = (Tool::Paintbrush, Options::default());
    let mut shown = seen(&e);
    e.take_dirty();
    let first = sum(&shown);
    for n in 0..40 {
        let what = act(&mut e, &mut t, &mut o, &mut d);
        assert!(!e.busy(), "seed {seed}, {n}: {what} left the mouse in the middle of something");
        // The window keeps what it showed, and draws again only where it is told to.
        let (dirty, now) = (e.take_dirty().or(EARLIER.take()), seen(&e));
        if (shown.0, shown.1) == (now.0, now.1) {
            let wrong = (0..now.2.len()).find(|&i| now.2[i] != shown.2[i] && !dirty.contains(i as i32 % now.0 as i32, i as i32 / now.0 as i32));
            assert!(wrong.is_none(), "seed {seed}, {n}: {what} changed pixel {:?} and only said {dirty:?}", wrong.map(|i| (i as u32 % now.0, i as u32 / now.0)));
        }
        shown = now;
        let frame = e.doc.bounds();
        assert!(e.doc.active < e.doc.layers.len() && e.doc.layers.iter().all(|l| l.px.bounds() == frame), "seed {seed}, {n}: {what}");
    }
    e.put_down();
    let last = e.history.steps().len() - 1;
    let mut back = vec![];
    for i in (0..=last).rev() {
        e.go_to(i, t);
        // A step that was left before its models were drawn well gets that now, and keeps it.
        e.sharpen();
        let saved = e.history.now().id;
        assert!(e.undrawn().is_none() && e.history.now().id == saved, "seed {seed}: step {i}");
        back.push(sum(&seen(&e)));
    }
    assert_eq!(back[last], first, "seed {seed}: all undone isn't what it began with");
    for i in 0..=last {
        e.go_to(i, t);
        assert!(e.undrawn().is_none(), "seed {seed}: step {i}, {}", e.history.now().name);
        assert_eq!(sum(&seen(&e)), back[last - i], "seed {seed}: step {i}, {}, differs on the way forward", e.history.now().name);
    }
}

#[test]
fn anything_goes() {
    let var = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<u64>().ok());
    if let Some(seed) = var("SEED") {
        return round(seed);
    }
    (1..=var("ROUNDS").unwrap_or(300)).for_each(round);
}
