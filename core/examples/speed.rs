//! How long things take on a big picture: `./build.sh cargo run --release --example speed`.
use std::time::Instant;
use thrivepaint_core::{adjust::*, blend::BlendMode, document::*, editor::*, effect::{Cut, Dabs, Dot, Edge, Effect, Fractal, Glass, Halftone, Linocut, Matrix, Mosaic, Pattern, Reduce, Shrink, Stop, Tiling, Waveform, Waves}, files::{self, Kind}, geom::*, history::History, ops, raster::Raster, selection::Selection, transform::Sampling};

fn main() {
    let (w, h) = (8000u32, 6000u32);
    let noisy = |k: u32, a: u8| {
        let px: Vec<[u8; 4]> = (0..w * h).map(|i| [((i % w) / 31 * k) as u8, ((i / w) / 23) as u8, (i.wrapping_mul(2654435761) >> 28) as u8, a]).collect();
        Raster::from_pixels(w, h, &px)
    };
    let mut layers: Vec<Layer> = (1..=4).map(|k| Layer::new(format!("Layer {k}"), noisy(k, if k == 1 { 255 } else { 120 }))).collect();
    layers[2].mode = BlendMode::Overlay;
    let doc = Document::of(w, h, layers);
    let time = |what: &str, f: &mut dyn FnMut()| {
        let t = Instant::now();
        f();
        println!("{:>9.2} ms  {what}", t.elapsed().as_secs_f64() * 1000.0);
    };
    println!("{w} x {h}, 4 layers");
    let all: Vec<Rect> = (0..h as i32).step_by(256).flat_map(|y| (0..w as i32).step_by(256).map(move |x| Rect::new(x, y, x + 256, y + 256).and(Rect::new(0, 0, w as i32, h as i32)))).collect();
    time("all of it made for the screen", &mut || drop(doc.compose_many(&all)));
    time("a window's worth (1920 x 1080)", &mut || drop(doc.compose_many(&all[..40])));
    time("small picture for the strip", &mut || drop(doc.thumb(None, 120)));
    time("small picture of a layer", &mut || drop(doc.thumb(Some(1), 88)));
    let mut e = Editor::new(doc.clone(), "Open");
    let mut o = Options::default();
    let none = Mods::default();
    for size in [20.0, 300.0] {
        o.tip.size = size;
        e.press(Tool::Paintbrush, &o, pt(1000.0, 1000.0), Button::Left, none, 1.0);
        e.take_dirty();
        let (mut draw, mut show, mut worst) = (0.0f64, 0.0f64, 0.0f64);
        for i in 1..=100 {
            let t = Instant::now();
            e.drag(&o, pt(1000.0 + i as f64 * 25.0, 1000.0 + (i as f64 / 8.0).sin() * 400.0), none, false);
            let a = t.elapsed().as_secs_f64() * 1000.0;
            let d = e.take_dirty();
            let hit: Vec<Rect> = all.iter().copied().filter(|r| !r.and(d).is_empty()).collect();
            drop(e.doc.compose_many(&hit));
            let b = t.elapsed().as_secs_f64() * 1000.0;
            (draw, show, worst) = (draw + a, show + b - a, worst.max(b));
        }
        println!("{:>9.2} ms  a brush {size} wide, each mouse move: drawing (+ {:.2} for the screen, worst {worst:.2})", draw / 100.0, show / 100.0);
        time("letting go", &mut || e.release(&o));
    }
    time("undo", &mut || e.undo(Tool::Paintbrush));
    o.tip.size = 2.0;
    e.press(Tool::RectSelect, &o, pt(1000.0, 1000.0), Button::Left, none, 1.0);
    time("selecting 3000 x 2000", &mut || e.drag(&o, pt(4000.0, 3000.0), none, false));
    e.release(&o);
    time("taking hold of it", &mut || e.press(Tool::MovePixels, &o, pt(2000.0, 2000.0), Button::Left, none, 4.0));
    time("moving it", &mut || e.drag(&o, pt(2500.0, 2300.0), none, false));
    time("moving it again", &mut || e.drag(&o, pt(2520.0, 2310.0), none, false));
    time("letting go", &mut || e.release(&o));
    e.press(Tool::MovePixels, &o, pt(2500.0, 2300.0), Button::Right, none, 4.0);
    time("turning it", &mut || e.drag(&o, pt(2500.0, 2400.0), none, false));
    time("letting go (bicubic)", &mut || e.release(&o));
    time("flatten", &mut || e.flatten());
    time("turn a quarter", &mut || e.turn(ops::Turn::Right));
    time("resize to a half, bicubic", &mut || e.resize(3000, 4000, 96.0, Sampling::Bicubic, false));
    let _ = History::new("x", doc.clone());
    for k in Kind::ALL {
        let name = k.endings()[0];
        let d = if k == Kind::Pdn { doc.clone() } else { e.doc.clone() };
        let mut out = vec![];
        time(&format!("write .{name}"), &mut || out = files::encode(&d, k, &files::Options::of(k)).unwrap());
        time(&format!("read .{name} ({} MB)", out.len() / 1_000_000), &mut || drop(files::read(&out).unwrap()));
    }
    // What stays open is drawn afresh on every move and every change of a setting.
    for (name, tool, to) in [("Shapes", Tool::Shapes, pt(7000.0, 5000.0)), ("Line", Tool::Line, pt(7000.0, 5000.0)), ("Gradient", Tool::Gradient, pt(7000.0, 5000.0)), ("Paint Bucket", Tool::PaintBucket, pt(1040.0, 1000.0)), ("Magic Wand", Tool::MagicWand, pt(1040.0, 1000.0))] {
        let mut e = Editor::new(doc.clone(), "Open");
        let mut o = Options { tip: thrivepaint_core::brush::Tip { size: 12.0, ..Options::default().tip }, draw: DrawMode::Both, tolerance: 0.1, ..Options::default() };
        e.press(tool, &o, pt(1000.0, 1000.0), Button::Left, none, 1.0);
        time(&format!("{name}: a move"), &mut || e.drag(&o, to, none, false));
        e.release(&o);
        (o.primary, o.tolerance) = ([200, 0, 0, 255], 0.2);
        time(&format!("{name}: a setting"), &mut || { e.tune(&o); });
    }
    // What each move of a slider takes, on the 48 megapixels and on 24 of them.
    let mut e = Editor::new(doc.clone(), "Open");
    for half in [false, true] {
        if half {
            e.doc.selection = Selection::rect(Rect::new(0, 0, 8000, 3000), e.doc.bounds()).map(std::sync::Arc::new);
        }
        let s = e.subject();
        println!("{}", if half { "half of it selected" } else { "all of it" });
        let light = |radius| Adjust::HighlightsShadows { highlights: 20.0, shadows: 60.0, clarity: 10.0, radius };
        for (name, a) in [
            ("Invert Colors", Adjust::InvertColors),
            ("Auto-Level", Adjust::AutoLevel),
            ("Brightness / Contrast", Adjust::BrightnessContrast { brightness: 10.0, contrast: 20.0 }),
            ("Hue / Saturation", Adjust::HueSaturation { hue: 40.0, saturation: 120.0, lightness: 10.0 }),
            ("Levels", Adjust::Levels([Level { gamma: 0.8, ..Level::default() }; 3])),
            ("Sepia", Adjust::Sepia(50.0)),
            ("Highlights / Shadows", light(1.25)),
            ("Highlights / Shadows, another radius", light(40.0)),
            ("Highlights / Shadows, the same radius", light(40.0)),
        ] {
            let mut px = None;
            time(name, &mut || px = Some(s.with(&a)));
            if a == Adjust::InvertColors {
                time("and showing it", &mut || {
                    e.try_pixels(px.take().unwrap());
                    drop(e.doc.compose_many(&all[..40]));
                });
            }
        }
        time("counting colors", &mut || drop(s.histogram()));
        let middle = (0.0, 0.0);
        let mosaic = |shape| Effect::Mosaic(Mosaic { shape, size: 24.0, bevel: 20.0, grout: 4.0, color: [128; 3], middle: false, light: 135.0, lightness: 0.0, shift: 0.0, anchor: middle, seed: 0 });
        for a in [
            Effect::Bokeh { radius: 25.0, boost: 0.0 },
            Effect::Fragment { count: 4, distance: 8.0, rotation: 0.0 },
            Effect::Gaussian { radius: 2.0, boost: 0.0 },
            Effect::Gaussian { radius: 100.0, boost: 0.0 },
            Effect::Median { radius: 10, percentile: 50.0 },
            Effect::Motion { angle: 25.0, distance: 10.0, centered: true, edge: Edge::Clamp },
            Effect::Radial { angle: 2.0, center: middle },
            Effect::Sketch { radius: 40.0, percentile: 50.0, smoothness: 3 },
            Effect::Square { radius: 2.0, boost: 0.0 },
            Effect::Surface { radius: 6, threshold: 15.0 },
            Effect::Zoom { distance: 1.25, focus: 2.0, center: middle },
            Effect::AddNoise { intensity: 64.0, saturation: 100.0, coverage: 100.0, seed: 1 },
            Effect::ReduceNoise { radius: 10, strength: 0.4 },
            Effect::DropShadow { radius: 10.0, distance: 5.0, angle: -45.0, opacity: 0.75, color: [0; 3], only: false },
            Effect::Glow { radius: 6.0, brightness: 10.0, contrast: 10.0 },
            Effect::RedEye(3.0),
            Effect::Sharpen { amount: 2.0, threshold: 0.0 },
            Effect::SoftenPortrait { softness: 5.0, lighting: 0.0, warmth: 10.0 },
            Effect::Straighten { angle: 1.0, how: Sampling::Bicubic },
            Effect::Vignette { center: middle, radius: 0.5, strength: 1.0 },
            Effect::Bulge { amount: 0.45, center: middle, edge: Edge::Clamp },
            Effect::Crystalize { size: 8, seed: 1 },
            Effect::Dents { scale: 25.0, refraction: 50.0, detail: 10.0, turbulence: 10.0, angle: 0.0, seed: 1 },
            Effect::FrostedGlass { far: 5.0, near: 0.0, diffusion: 1.0, smoothness: 2, seed: 1 },
            Effect::Morphology { width: 5, height: 5, erode: false },
            Effect::Pixelate { size: 2, down: Shrink::Multisample, up: Sampling::Nearest },
            Effect::PolarInversion { amount: 1.0, center: middle, edge: Edge::Mirror },
            Effect::Spherize { amount: 50.0, radius: 100.0, center: middle, edge: Edge::Clamp },
            Effect::TileReflection { angle: 30.0, size: 40.0, curvature: 8.0, center: middle, edge: Edge::Mirror },
            Effect::Twist { amount: 30.0, size: 1.0, center: middle },
            Effect::Waves(Waves { pattern: Pattern::Linear, form: Waveform::Sine, amplitude: 10.0, length: 10.0, lobes: 6.0, damping: 0.0, angle: 0.0, phase: 0.0, center: middle, edge: Edge::Mirror }),
            Effect::Clouds { scale: 250.0, roughness: 0.5, seed: 1, colors: [[0, 0, 0, 255], [255; 4]], lay: Some(BlendMode::Normal) },
            Effect::Fractal { kind: Fractal::Julia, factor: 4.0, zoom: 1.0, angle: 0.0, lay: None },
            Effect::Fractal { kind: Fractal::Mandelbrot { invert: false }, factor: 1.0, zoom: 10.0, angle: 0.0, lay: None },
            Effect::Turbulence { octaves: 4, period: 100.0, sum: false, seed: 1, lay: Some(BlendMode::Normal) },
            Effect::EdgeDetect { strength: 0.5, blurring: 0.0, prewitt: false, overlay: false },
            Effect::Emboss(0.0),
            Effect::Halftone(Halftone { pattern: Dot::Dots, mono: false, size: 8.0, angle: 0.0, black: 75.0, softness: 0.0 }),
            Effect::Outline { thickness: 3, intensity: 50.0 },
            Effect::Relief(45.0),
            Effect::InkSketch { outline: 50.0, coloring: 50.0 },
            Effect::Linocut(Linocut { lines: Cut::Parallel, angle: 45.0, spacing: 8.0, contrast: 1.0, gamma: 1.0, roughness: 20.0, ink: [0; 3], paper: [245, 242, 233], seed: 0 }),
            mosaic(Tiling::Square),
            mosaic(Tiling::Cobblestone),
            mosaic(Tiling::FishScale),
            Effect::OilPainting { brush: 3, coarseness: 50 },
            Effect::PencilSketch { tip: 2.0, range: 0.0 },
            Effect::Pointillism(Dabs { size: 12.0, fill: 141.0, tone: 100.0, scatter: 100.0, hues: 25.0, ground: [255; 4], seed: 0 }),
            Effect::StainedGlass(Glass { size: 20.0, middle: false, border: 15.0, bevel: 50.0, light: 135.0, color: [0; 3], seed: 0 }),
            Effect::OrderedDither { matrix: Matrix::Bayer(8), levels: 4, strength: 100.0, seed: 0 },
            Effect::Quantize { how: Reduce::Octree, colors: 256, level: 7, threshold: 128 },
            Effect::Quantize { how: Reduce::MedianCut, colors: 256, level: 0, threshold: 128 },
        ] {
            time(a.name(), &mut || drop(s.affected(&a, &Stop::default())));
        }
    }
}
