//! The windows of the Effects menu. What can be set in each, how far it goes and where it starts was
//! read off the pictures in Paint.NET's manual. Its Quality sliders are missing: here there is only
//! the best. A window starts with what was last set in it, until the program is closed.

use crate::{app::App, controls::*, trial::Trial};
use gtk::{glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use thrivepaint_core::{
    blend::BlendMode,
    effect::{Cut, Dabs, Dot, Edge, Effect, Fractal, Glass, Halftone, Lay, Linocut, Matrix, Mosaic, Pattern, Reduce, RotateZoom, Shrink, Tiling, Waveform, Waves},
    transform::Sampling,
    Px,
};

/// One thing to set. Each is a number, or two, in the order they stand in.
enum Part {
    Number(Knob),
    Angle(Knob),
    /// Two numbers, and after them whether one follows the other.
    Pair(Knob, Knob),
    /// Two numbers: across and down.
    Place(&'static str),
    /// Where the middle of the layer goes, from -10 to 10 halves of it across and down.
    Pan(&'static str),
    /// 0 or 1.
    Check(&'static str, bool),
    /// Which one, from 0, and which at first.
    Pick(&'static str, fn() -> Vec<&'static str>, usize),
    /// Red, green and blue, 8 bits each: what it says when pointed at, and which at first.
    Color(&'static str, &'static str, [u8; 3]),
    /// The same and after it how much it covers, up to 255.
    Clear(&'static str, Px),
    /// The same two, but it always starts as the primary color, or the secondary one.
    Paint(&'static str, bool),
    /// Anything, as long as it is another one. What it says when pointed at.
    Shuffle(&'static str),
    Note(&'static str),
    /// From here on they are on another page, with this on its tab.
    Tab(&'static str),
    /// Out of reach unless the others are set so that it does something.
    When(&'static Part, fn(&[f64]) -> bool),
}
use Part::*;

impl Part {
    fn start(&self, app: &App) -> Vec<f64> {
        match self {
            Number(k) | Angle(k) => vec![k.home],
            Pair(a, b) => vec![a.home, b.home, 1.0],
            Place(_) | Pan(_) => vec![0.0, 0.0],
            Check(_, on) => vec![*on as u8 as f64],
            Pick(.., home) => vec![*home as f64],
            Color(.., c) => vec![bits([c[0], c[1], c[2], 255])],
            Clear(.., c) => vec![bits(*c), c[3] as f64],
            Shuffle(_) => vec![0.0],
            Paint(_, first) => {
                let c = app.color(*first);
                vec![bits(c), c[3] as f64]
            }
            Note(_) | Tab(_) => vec![],
            When(p, _) => p.start(app),
        }
    }
}

struct Kind {
    id: &'static str,
    name: &'static str,
    parts: &'static [Part],
    make: fn(&[f32]) -> Effect,
}

const fn whole(name: &'static str, lo: f64, hi: f64, home: f64) -> Part {
    Number(knob(name, lo, hi, home, ""))
}

const fn exact(name: &'static str, lo: f64, hi: f64, home: f64) -> Part {
    Number(Knob { digits: 2, ..knob(name, lo, hi, home, "") })
}

/// Finer at the low end.
const fn wide(name: &'static str, lo: f64, hi: f64, home: f64) -> Part {
    Number(Knob { digits: 2, square: true, ..knob(name, lo, hi, home, "") })
}

const fn angle(name: &'static str, far: f64, home: f64) -> Part {
    Angle(Knob { digits: 2, ..knob(name, -far, far, home, "") })
}

fn bits(c: Px) -> f64 {
    ((c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32) as f64
}

fn px(bits: f64, alpha: f64) -> Px {
    let c = bits as u32;
    [(c >> 16) as u8, (c >> 8) as u8, c as u8, alpha as u8]
}

fn rgb(bits: f32) -> [u8; 3] {
    let [r, g, b, _] = px(bits as f64, 255.0);
    [r, g, b]
}

/// What happens past the edge, and which of them at first.
const fn edges(home: usize) -> Part {
    Pick("Edge Behavior", || vec!["Clamp", "Wrap", "Mirror", "Transparent"], home)
}

fn edge(v: f32) -> Edge {
    Edge::ALL[v as usize]
}

/// How it goes onto the layer: instead of what is there, or as a layer of its own would.
const fn blend(home: usize) -> Part {
    Pick("Blend Mode", || ["Overwrite"].into_iter().chain(BlendMode::ALL.map(|m| m.label())).collect(), home)
}

fn lay(v: f32) -> Lay {
    (v > 0.0).then(|| BlendMode::ALL[v as usize - 1])
}

fn sampling() -> Vec<&'static str> {
    vec!["Bicubic", "Nearest Neighbor", "Bilinear"]
}

/// The pattern of the waves is the first thing in their window.
fn pattern(v: &[f64]) -> Pattern {
    Pattern::ALL[v[0] as usize]
}

/// So much of a screen's height goes to the desktop's bar, the window's title and its buttons.
const BESIDES: i32 = 190;

const ANOTHER: Part = Shuffle("The same once more, only by another chance");
const BOOST: Part = exact("Gamma Boost", -1.0, 2.0, 0.0);
const HOW: [Sampling; 3] = [Sampling::Bicubic, Sampling::Nearest, Sampling::Bilinear];

/// Where the color of a tile comes from.
const FROM: fn() -> Vec<&'static str> = || vec!["Average", "Center pixel"];
const PICK: &str = "Click to pick another color";

static KINDS: [Kind; 49] = [
    Kind { id: "ink-sketch", name: "Ink Sketch", parts: &[whole("Ink Outline", 0.0, 99.0, 50.0), whole("Coloring", 0.0, 100.0, 50.0)], make: |v| Effect::InkSketch { outline: v[0], coloring: v[1] } },
    Kind {
        id: "linocut",
        name: "Linocut",
        parts: &[
            Tab("Linocut"),
            Pick("Line mode", || Cut::ALL.map(|c| c.label()).to_vec(), 0),
            angle("Angle", 180.0, 45.0),
            wide("Line spacing", 2.0, 64.0, 8.0),
            wide("Contrast", 0.0, 5.0, 1.0),
            wide("Gamma", 0.1, 5.0, 1.0),
            whole("Roughness", 0.0, 100.0, 20.0),
            When(&ANOTHER, |v| v[5] > 0.0),
            Tab("Colors"),
            Color("Ink color", PICK, [0; 3]),
            Color("Paper color", PICK, [245, 242, 233]),
        ],
        make: |v| {
            let ([ink, paper], lines) = ([v[7], v[8]].map(rgb), Cut::ALL[v[0] as usize]);
            Effect::Linocut(Linocut { lines, angle: v[1], spacing: v[2], contrast: v[3], gamma: v[4], roughness: v[5], seed: v[6] as u32, ink, paper })
        },
    },
    Kind {
        id: "mosaic",
        name: "Mosaic",
        parts: &[
            Tab("Mosaic"),
            Pick("Tile shape", || Tiling::ALL.map(|t| t.label()).to_vec(), 0),
            wide("Tile size", 4.0, 200.0, 24.0),
            whole("Bevel depth", 0.0, 100.0, 20.0),
            whole("Grout width", 0.0, 50.0, 4.0),
            When(&Color("Grout color", PICK, [128; 3]), |v| v[3] > 0.0),
            When(&ANOTHER, |v| v[8] > 0.0 || v[9] > 0.0 || Tiling::ALL[v[0] as usize] == Tiling::Cobblestone),
            Tab("Adjustments"),
            Pick("Tile color", FROM, 0),
            When(&angle("Light angle", 180.0, 135.0), |v| v[2] > 0.0),
            whole("Lightness jitter", 0.0, 100.0, 0.0),
            whole("Position jitter", 0.0, 100.0, 0.0),
            Place("Anchor"),
        ],
        make: |v| {
            let (shape, color, middle) = (Tiling::ALL[v[0] as usize], rgb(v[4]), v[6] > 0.0);
            Effect::Mosaic(Mosaic { shape, size: v[1], bevel: v[2], grout: v[3], color, middle, light: v[7], lightness: v[8], shift: v[9], anchor: (v[10], v[11]), seed: v[5] as u32 })
        },
    },
    Kind { id: "oil-painting", name: "Oil Painting", parts: &[whole("Brush size", 1.0, 8.0, 3.0), whole("Coarseness", 3.0, 255.0, 50.0)], make: |v| Effect::OilPainting { brush: v[0] as i32, coarseness: v[1] as i32 } },
    Kind { id: "pencil-sketch", name: "Pencil Sketch", parts: &[exact("Pencil tip size", 1.0, 20.0, 2.0), exact("Range", -20.0, 20.0, 0.0)], make: |v| Effect::PencilSketch { tip: v[0], range: v[1] } },
    Kind {
        id: "pointillism",
        name: "Pointillism",
        parts: &[
            wide("Cell size", 3.0, 64.0, 12.0),
            whole("Cell fill", 10.0, 200.0, 141.0),
            whole("Tone response", 0.0, 100.0, 100.0),
            whole("Placement jitter", 0.0, 100.0, 100.0),
            whole("Color jitter", 0.0, 100.0, 25.0),
            Clear("Background color", [255; 4]),
            ANOTHER,
        ],
        make: |v| Effect::Pointillism(Dabs { size: v[0], fill: v[1], tone: v[2], scatter: v[3], hues: v[4], ground: px(v[5] as f64, v[6] as f64), seed: v[7] as u32 }),
    },
    Kind {
        id: "stained-glass",
        name: "Stained Glass",
        parts: &[
            wide("Cell size", 2.0, 200.0, 20.0),
            Pick("Cell color", FROM, 0),
            whole("Border width", 0.0, 100.0, 15.0),
            whole("Bevel depth", 0.0, 100.0, 50.0),
            When(&angle("Light angle", 180.0, 135.0), |v| v[3] > 0.0),
            When(&Color("Lead color", PICK, [0; 3]), |v| v[2] > 0.0),
            ANOTHER,
        ],
        make: |v| Effect::StainedGlass(Glass { size: v[0], middle: v[1] > 0.0, border: v[2], bevel: v[3], light: v[4], color: rgb(v[5]), seed: v[6] as u32 }),
    },
    Kind { id: "bokeh", name: "Bokeh Blur", parts: &[wide("Radius", 0.0, 300.0, 25.0), BOOST], make: |v| Effect::Bokeh { radius: v[0], boost: v[1] } },
    Kind {
        id: "fragment",
        name: "Fragment Blur",
        parts: &[whole("Fragment Count", 2.0, 50.0, 4.0), whole("Distance", 0.0, 400.0, 8.0), angle("Rotation", 180.0, 0.0)],
        make: |v| Effect::Fragment { count: v[0] as u32, distance: v[1], rotation: v[2] },
    },
    Kind { id: "gaussian", name: "Gaussian Blur", parts: &[wide("Radius", 0.0, 300.0, 2.0), BOOST], make: |v| Effect::Gaussian { radius: v[0], boost: v[1] } },
    Kind { id: "median", name: "Median Blur", parts: &[whole("Radius", 0.0, 100.0, 10.0), whole("Percentile", 0.0, 100.0, 50.0)], make: |v| Effect::Median { radius: v[0] as i32, percentile: v[1] } },
    Kind {
        id: "motion",
        name: "Motion Blur",
        parts: &[angle("Angle", 180.0, 25.0), whole("Distance", 1.0, 500.0, 10.0), Check("Centered", true), edges(0)],
        make: |v| Effect::Motion { angle: v[0], distance: v[1], centered: v[2] > 0.0, edge: edge(v[3]) },
    },
    Kind { id: "radial", name: "Radial Blur", parts: &[angle("Angle", 180.0, 2.0), Place("Center")], make: |v| Effect::Radial { angle: v[0], center: (v[1], v[2]) } },
    Kind {
        id: "sketch",
        name: "Sketch Blur",
        parts: &[Number(Knob { square: true, ..knob("Radius", 0.0, 640.0, 40.0, "") }), whole("Percentile", 0.0, 100.0, 50.0), whole("Smoothness", 1.0, 20.0, 3.0)],
        make: |v| Effect::Sketch { radius: v[0], percentile: v[1], smoothness: v[2] as u32 },
    },
    Kind { id: "square", name: "Square Blur", parts: &[wide("Radius", 0.0, 300.0, 2.0), BOOST], make: |v| Effect::Square { radius: v[0], boost: v[1] } },
    Kind { id: "surface", name: "Surface Blur", parts: &[whole("Radius", 1.0, 100.0, 6.0), whole("Threshold", 1.0, 100.0, 15.0)], make: |v| Effect::Surface { radius: v[0] as i32, threshold: v[1] } },
    Kind { id: "zoom", name: "Zoom Blur", parts: &[wide("Distance", 1.0, 4.5, 1.25), exact("Focus", 0.0, 6.0, 2.0), Place("Center")], make: |v| Effect::Zoom { distance: v[0], focus: v[1], center: (v[2], v[3]) } },
    Kind {
        id: "ordered-dither",
        name: "Ordered Dither",
        parts: &[
            Pick("Matrix", || Matrix::ALL.map(|m| m.label()).to_vec(), 2),
            whole("Levels", 2.0, 32.0, 4.0),
            whole("Strength", 0.0, 100.0, 100.0),
            When(&ANOTHER, |v| Matrix::ALL[v[0] as usize].by_chance()),
        ],
        make: |v| Effect::OrderedDither { matrix: Matrix::ALL[v[0] as usize], levels: v[1] as u32, strength: v[2], seed: v[3] as u32 },
    },
    Kind {
        id: "quantize",
        name: "Quantize / Dither",
        parts: &[
            Pick("Algorithm", || Reduce::ALL.map(|r| r.label()).to_vec(), 0),
            whole("Colors", 2.0, 256.0, 256.0),
            whole("Dithering level", 0.0, 8.0, 7.0),
            whole("Transparency threshold", 0.0, 255.0, 128.0),
            Note("Pixels that cover less than the threshold become fully transparent."),
        ],
        make: |v| Effect::Quantize { how: Reduce::ALL[v[0] as usize], colors: v[1] as u32, level: v[2] as u32, threshold: v[3] as u8 },
    },
    Kind {
        id: "bulge",
        name: "Bulge",
        parts: &[exact("Bulge", -3.0, 1.0, 0.45), Place("Center"), edges(0)],
        make: |v| Effect::Bulge { amount: v[0], center: (v[1], v[2]), edge: edge(v[3]) },
    },
    Kind { id: "crystalize", name: "Crystalize", parts: &[whole("Cell Size", 2.0, 250.0, 8.0), ANOTHER], make: |v| Effect::Crystalize { size: v[0] as i32, seed: v[1] as u32 } },
    Kind {
        id: "dents",
        name: "Dents",
        parts: &[
            wide("Scale", 1.0, 200.0, 25.0),
            wide("Refraction", 0.0, 200.0, 50.0),
            whole("Detail", 0.0, 100.0, 10.0),
            wide("Turbulence", 0.0, 100.0, 10.0),
            angle("Angle", 180.0, 0.0),
            ANOTHER,
        ],
        make: |v| Effect::Dents { scale: v[0], refraction: v[1], detail: v[2], turbulence: v[3], angle: v[4], seed: v[5] as u32 },
    },
    Kind {
        id: "frosted-glass",
        name: "Frosted Glass",
        parts: &[
            wide("Maximum Scatter Radius", 0.0, 200.0, 5.0),
            wide("Minimum Scatter Radius", 0.0, 200.0, 0.0),
            exact("Diffusion", 0.0, 3.0, 1.0),
            whole("Smoothness", 1.0, 8.0, 2.0),
            ANOTHER,
        ],
        make: |v| Effect::FrostedGlass { far: v[0], near: v[1], diffusion: v[2], smoothness: v[3] as u32, seed: v[4] as u32 },
    },
    Kind {
        id: "morphology",
        name: "Morphology",
        parts: &[Pair(knob("Width", 1.0, 100.0, 5.0, ""), knob("Height", 1.0, 100.0, 5.0, "")), Pick("Mode", || vec!["Dilate", "Erode"], 0)],
        make: |v| Effect::Morphology { width: v[0] as i32, height: v[1] as i32, erode: v[3] > 0.0 },
    },
    Kind {
        id: "pixelate",
        name: "Pixelate",
        parts: &[whole("Cell Size", 2.0, 250.0, 2.0), Pick("Scale Down", || Shrink::ALL.map(|s| s.label()).to_vec(), 2), Pick("Scale Up", sampling, 1)],
        make: |v| Effect::Pixelate { size: v[0] as i32, down: Shrink::ALL[v[1] as usize], up: HOW[v[2] as usize] },
    },
    Kind {
        id: "polar-inversion",
        name: "Polar Inversion",
        parts: &[exact("Scale", -8.0, 8.0, 1.0), Place("Offset"), edges(2)],
        make: |v| Effect::PolarInversion { amount: v[0], center: (v[1], v[2]), edge: edge(v[3]) },
    },
    Kind {
        id: "spherize",
        name: "Spherize",
        parts: &[exact("Amount", -100.0, 100.0, 50.0), exact("Radius", 0.0, 100.0, 100.0), Place("Center"), edges(0)],
        make: |v| Effect::Spherize { amount: v[0], radius: v[1], center: (v[2], v[3]), edge: edge(v[4]) },
    },
    Kind {
        id: "tile-reflection",
        name: "Tile Reflection",
        parts: &[angle("Angle", 180.0, 30.0), exact("Tile Size", 2.0, 250.0, 40.0), exact("Curvature", -200.0, 200.0, 8.0), Place("Offset"), edges(2)],
        make: |v| Effect::TileReflection { angle: v[0], size: v[1], curvature: v[2], center: (v[3], v[4]), edge: edge(v[5]) },
    },
    Kind {
        id: "twist",
        name: "Twist",
        parts: &[exact("Amount / Direction", -200.0, 200.0, 30.0), exact("Size", 0.01, 2.0, 1.0), Place("Center")],
        make: |v| Effect::Twist { amount: v[0], size: v[1], center: (v[2], v[3]) },
    },
    Kind {
        id: "waves",
        name: "Waves",
        parts: &[
            Pick("Pattern", || Pattern::ALL.map(|p| p.label()).to_vec(), 0),
            Pick("Waveform", || Waveform::ALL.map(|f| f.label()).to_vec(), 0),
            exact("Amplitude", -50.0, 50.0, 10.0),
            wide("Wavelength", 1.0, 200.0, 10.0),
            When(&whole("Lobes", 1.0, 64.0, 6.0), |v| matches!(pattern(v), Pattern::Angular | Pattern::Spiral)),
            When(&exact("Damping", 0.0, 10.0, 0.0), |v| !matches!(pattern(v), Pattern::Linear | Pattern::Angular)),
            When(&angle("Angle", 180.0, 0.0), |v| !matches!(pattern(v), Pattern::Radial | Pattern::Tangential | Pattern::FromEdge)),
            angle("Phase", 180.0, 0.0),
            When(&Place("Center"), |v| !matches!(pattern(v), Pattern::Linear | Pattern::FromEdge)),
            edges(2),
        ],
        make: |v| {
            let (pattern, form) = (Pattern::ALL[v[0] as usize], Waveform::ALL[v[1] as usize]);
            Effect::Waves(Waves { pattern, form, amplitude: v[2], length: v[3], lobes: v[4], damping: v[5], angle: v[6], phase: v[7], center: (v[8], v[9]), edge: edge(v[10]) })
        },
    },
    Kind {
        id: "add-noise",
        name: "Add Noise",
        parts: &[whole("Intensity", 0.0, 100.0, 64.0), whole("Color Saturation", 0.0, 400.0, 100.0), whole("Coverage", 0.0, 100.0, 100.0), Shuffle("The same amount of noise, strewn another way")],
        make: |v| Effect::AddNoise { intensity: v[0], saturation: v[1], coverage: v[2], seed: v[3] as u32 },
    },
    Kind { id: "reduce-noise", name: "Reduce Noise", parts: &[whole("Radius", 0.0, 200.0, 10.0), exact("Strength", 0.0, 1.0, 0.4)], make: |v| Effect::ReduceNoise { radius: v[0] as i32, strength: v[1] } },
    Kind {
        id: "drop-shadow",
        name: "Drop Shadow",
        parts: &[
            wide("Shadow Radius", 0.0, 300.0, 10.0),
            exact("Distance", 0.0, 100.0, 5.0),
            angle("Angle", 180.0, -45.0),
            exact("Opacity", 0.0, 1.0, 0.75),
            Color("Color", "The shadow's color: click to pick another", [0; 3]),
            Check("Only draw shadow", false),
            Note("What throws the shadow has to stand on a layer with transparency round it."),
        ],
        make: |v| {
            let [r, g, b, _] = px(v[4] as f64, 0.0);
            Effect::DropShadow { radius: v[0], distance: v[1], angle: v[2], opacity: v[3], color: [r, g, b], only: v[5] > 0.0 }
        },
    },
    Kind {
        id: "glow",
        name: "Glow",
        parts: &[whole("Radius", 1.0, 20.0, 6.0), whole("Brightness", -100.0, 100.0, 10.0), whole("Contrast", -100.0, 100.0, 10.0)],
        make: |v| Effect::Glow { radius: v[0], brightness: v[1], contrast: v[2] },
    },
    Kind {
        id: "red-eye",
        name: "Red Eye Removal",
        parts: &[whole("Strength", 1.0, 5.0, 3.0), Note("For best results, select each eye first with a selection tool.")],
        make: |v| Effect::RedEye(v[0]),
    },
    Kind { id: "sharpen", name: "Sharpen", parts: &[exact("Amount", 0.0, 10.0, 2.0), exact("Threshold", 0.0, 1.0, 0.0)], make: |v| Effect::Sharpen { amount: v[0], threshold: v[1] } },
    Kind {
        id: "soften",
        name: "Soften Portrait",
        parts: &[whole("Softness", 0.0, 10.0, 5.0), whole("Lighting", -20.0, 20.0, 0.0), whole("Warmth", 0.0, 20.0, 10.0)],
        make: |v| Effect::SoftenPortrait { softness: v[0], lighting: v[1], warmth: v[2] },
    },
    Kind { id: "straighten", name: "Straighten", parts: &[angle("Angle", 45.0, 0.0), Pick("Sampling", sampling, 0)], make: |v| Effect::Straighten { angle: v[0], how: HOW[v[1] as usize] } },
    Kind { id: "vignette", name: "Vignette", parts: &[Place("Center"), wide("Radius", 0.1, 4.0, 0.5), exact("Strength", 0.0, 1.0, 1.0)], make: |v| Effect::Vignette { center: (v[0], v[1]), radius: v[2], strength: v[3] } },
    Kind {
        id: "clouds",
        name: "Clouds",
        parts: &[whole("Scale", 2.0, 1000.0, 250.0), exact("Roughness", 0.0, 1.0, 0.5), blend(1), ANOTHER, Paint("Color 1", true), Paint("Color 2", false)],
        make: |v| {
            let colors = [4, 6].map(|i| px(v[i] as f64, v[i + 1] as f64));
            Effect::Clouds { scale: v[0], roughness: v[1], seed: v[3] as u32, colors, lay: lay(v[2]) }
        },
    },
    Kind {
        id: "julia",
        name: "Julia Fractal",
        parts: &[exact("Factor", 1.0, 10.0, 4.0), wide("Zoom", 0.1, 50.0, 1.0), angle("Angle", 180.0, 0.0), blend(0)],
        make: |v| Effect::Fractal { kind: Fractal::Julia, factor: v[0], zoom: v[1], angle: v[2], lay: lay(v[3]) },
    },
    Kind {
        id: "mandelbrot",
        name: "Mandelbrot Fractal",
        parts: &[exact("Factor", 1.0, 10.0, 1.0), wide("Zoom", 0.0, 100.0, 10.0), angle("Angle", 180.0, 0.0), Check("Invert Colors", false), blend(0)],
        make: |v| Effect::Fractal { kind: Fractal::Mandelbrot { invert: v[3] > 0.0 }, factor: v[0], zoom: v[1], angle: v[2], lay: lay(v[4]) },
    },
    Kind {
        id: "turbulence",
        name: "Turbulence",
        parts: &[whole("Octaves", 1.0, 15.0, 4.0), wide("Period", 1.0, 1000.0, 100.0), Pick("Noise", || vec!["Turbulence", "Fractal Sum"], 0), blend(1), ANOTHER],
        make: |v| Effect::Turbulence { octaves: v[0] as u32, period: v[1], sum: v[2] > 0.0, seed: v[4] as u32, lay: lay(v[3]) },
    },
    Kind {
        id: "edge-detect",
        name: "Edge Detect",
        parts: &[exact("Strength", 0.0, 1.0, 0.5), exact("Blurring", 0.0, 10.0, 0.0), Pick("Algorithm", || vec!["Sobel", "Prewitt"], 0), Check("Overlay Edges", false)],
        make: |v| Effect::EdgeDetect { strength: v[0], blurring: v[1], prewitt: v[2] > 0.0, overlay: v[3] > 0.0 },
    },
    Kind { id: "emboss", name: "Emboss", parts: &[angle("Angle", 180.0, 0.0)], make: |v| Effect::Emboss(v[0]) },
    Kind {
        id: "halftone",
        name: "Halftone",
        parts: &[
            Pick("Pattern", || Dot::ALL.map(|d| d.label()).to_vec(), 0),
            Check("Monochrome", false),
            wide("Cell Size", 2.0, 200.0, 8.0),
            angle("Angle", 180.0, 0.0),
            When(&whole("Black Generation", 0.0, 100.0, 75.0), |v| v[1] == 0.0),
            whole("Softness", 0.0, 100.0, 0.0),
        ],
        make: |v| Effect::Halftone(Halftone { pattern: Dot::ALL[v[0] as usize], mono: v[1] > 0.0, size: v[2], angle: v[3], black: v[4], softness: v[5] }),
    },
    Kind { id: "outline", name: "Outline", parts: &[whole("Thickness", 1.0, 100.0, 3.0), whole("Intensity", 0.0, 100.0, 50.0)], make: |v| Effect::Outline { thickness: v[0] as i32, intensity: v[1] } },
    Kind { id: "relief", name: "Relief", parts: &[angle("Angle", 180.0, 45.0)], make: |v| Effect::Relief(v[0]) },
    // In the Layers menu. Its ranges and where it starts are Paint.NET 5.2's.
    Kind {
        id: "layer-rotate-zoom",
        name: "Rotate / Zoom",
        parts: &[
            angle("Angle", 180.0, 0.0),
            exact("Roll direction", -180.0, 180.0, 0.0),
            exact("Roll amount", 0.0, 90.0, 0.0),
            Pan("Pan"),
            wide("Zoom", 0.06, 16.0, 1.0),
            whole("Quality", 1.0, 8.0, 1.0),
            Pick("Tiling Mode", || vec!["None", "Repeat", "Mirror"], 0),
            Pick("Sampling", || vec!["Nearest Neighbor", "Bilinear"], 1),
        ],
        make: |v| {
            Effect::RotateZoom(RotateZoom {
                angle: v[0],
                direction: v[1],
                roll: v[2],
                pan: (v[3], v[4]),
                zoom: v[5],
                quality: v[6] as u32,
                tiling: [Edge::Transparent, Edge::Wrap, Edge::Mirror][v[7] as usize],
                sampling: [Sampling::Nearest, Sampling::Bilinear][v[8] as usize],
            })
        },
    },
];

/// What is set, and what follows from it.
struct Set {
    trial: Rc<Trial>,
    make: fn(&[f32]) -> Effect,
    values: RefCell<Vec<f64>>,
    /// What is out of reach at times, and when it isn't.
    when: RefCell<Vec<(glib::WeakRef<gtk::Box>, fn(&[f64]) -> bool)>>,
}

impl Set {
    fn put(&self, i: usize, v: f64) {
        if std::mem::replace(&mut self.values.borrow_mut()[i], v) != v {
            self.show();
        }
    }

    fn show(&self) {
        for (w, on) in self.when.borrow().iter() {
            w.upgrade().iter().for_each(|w| w.set_sensitive(on(&self.values.borrow())));
        }
        // A color takes 24 bits, which is just what these hold.
        let v: Vec<f32> = self.values.borrow().iter().map(|v| *v as f32).collect();
        self.trial.show((self.make)(&v));
    }
}

/// Opens the window of an effect. Says whether it is one.
pub fn open(app: &Rc<App>, id: &str) -> bool {
    let Some(kind) = KINDS.iter().find(|k| k.id == id) else { return false };
    let Some(trial) = Trial::effect(app) else { return true };
    let mut before = app.effect_values.borrow().get(id).cloned().unwrap_or_default().into_iter();
    let values = kind.parts.iter().flat_map(|p| {
        let start = p.start(app);
        let was: Vec<f64> = before.by_ref().take(start.len()).collect();
        if was.is_empty() || matches!(p, Paint(..)) { start } else { was }
    });
    let set = Rc::new(Set { trial: trial.clone(), make: kind.make, values: RefCell::new(values.collect()), when: RefCell::default() });
    let mut body = column();
    let mut pages: Vec<(&str, gtk::Box)> = vec![];
    let mut numbers = vec![];
    let mut i = 0;
    for p in kind.parts {
        if let Tab(name) = p {
            body = column();
            pages.push((name, body.clone()));
            continue;
        }
        let all = column();
        body.append(&all);
        let p = match p {
            When(p, on) => {
                set.when.borrow_mut().push((all.downgrade(), *on));
                p
            }
            p => p,
        };
        let now = |n: usize| set.values.borrow()[n];
        // A number goes where it was, and from then on says when it moves.
        let mut follow = |s: &Slider, i: usize| {
            s.level.set_value(now(i));
            let set = set.clone();
            s.level.connect_value_changed(move |l| set.put(i, l.value()));
            numbers.push(s.number.clone());
        };
        match p {
            Number(k) | Angle(k) => {
                let s = if matches!(p, Angle(_)) { dial(k) } else { slider(k) };
                follow(&s, i);
                all.append(&heading(k.name));
                all.append(&s.row);
            }
            Pair(a, b) => {
                let two = [slider(a), slider(b)];
                let linked = gtk::CheckButton::builder().label("Linked").active(now(i + 2) > 0.0).tooltip_text("One goes along with the other").margin_top(6).build();
                for (n, (s, k)) in two.iter().zip([a, b]).enumerate() {
                    s.level.set_value(now(i + n));
                    let (set, other) = (set.clone(), two[1 - n].level.downgrade());
                    s.level.connect_value_changed(move |l| {
                        let on = set.values.borrow()[i + 2] > 0.0;
                        if on {
                            // Both are set before either shows.
                            set.values.borrow_mut()[i + 1 - n] = l.value();
                        }
                        set.put(i + n, l.value());
                        if let Some(o) = other.upgrade().filter(|_| on) {
                            o.set_value(l.value());
                        }
                    });
                    numbers.push(s.number.clone());
                    all.append(&heading(k.name));
                    all.append(&s.row);
                }
                let (set, [first, second]) = (set.clone(), two.each_ref().map(|s| s.level.downgrade()));
                linked.connect_toggled(move |b| {
                    set.values.borrow_mut()[i + 2] = b.is_active() as u8 as f64;
                    if let (true, Some(a), Some(b)) = (b.is_active(), first.upgrade(), second.upgrade()) {
                        b.set_value(a.value());
                    }
                });
                all.append(&linked);
            }
            Place(name) | Pan(name) => {
                let pan = matches!(p, Pan(_));
                let Some(small) = trial.subject().map(|s| if pan { s.layer_thumb(76) } else { s.thumb(76) }) else { return true };
                let (row, two) = place(small, (0.0, 0.0), if pan { 10.0 } else { 1.0 });
                follow(&two[0], i);
                follow(&two[1], i + 1);
                all.append(&heading(name));
                all.append(&row);
            }
            Check(name, _) => {
                let b = gtk::CheckButton::builder().label(*name).active(now(i) > 0.0).margin_top(6).build();
                let set = set.clone();
                b.connect_toggled(move |b| set.put(i, b.is_active() as u8 as f64));
                all.append(&b);
            }
            Pick(name, items, _) => {
                let d = gtk::DropDown::from_strings(&items());
                d.set_selected(now(i) as u32);
                let set = set.clone();
                d.connect_selected_notify(move |d| set.put(i, d.selected() as f64));
                let line = gtk::Box::builder().spacing(8).margin_top(6).build();
                line.append(&heading(name));
                line.append(&d);
                all.append(&line);
            }
            Color(name, ..) | Clear(name, ..) | Paint(name, _) => {
                let line = gtk::Box::builder().spacing(8).margin_top(6).build();
                line.append(&heading(name));
                let set = set.clone();
                line.append(&match p {
                    Color(_, tip, home) => color(tip, px(now(i), 255.0), false, Some(("first", [home[0], home[1], home[2], 255])), move |c| set.put(i, bits(c))),
                    _ => {
                        let home = match p {
                            Clear(.., home) => ("first", *home),
                            Paint(_, true) => ("primary", app.color(true)),
                            _ => ("secondary", app.color(false)),
                        };
                        color(PICK, px(now(i), now(i + 1)), true, Some(home), move |c| {
                            set.values.borrow_mut()[i + 1] = c[3] as f64;
                            set.values.borrow_mut()[i] = bits(c);
                            set.show();
                        })
                    }
                });
                all.append(&line);
            }
            Shuffle(tip) => {
                let b = gtk::Button::builder().label("Randomize").focus_on_click(false).tooltip_text(*tip).halign(gtk::Align::Start).margin_top(6).build();
                let set = set.clone();
                b.connect_clicked(move |_| set.put(i, (glib::random_int() >> 8) as f64));
                all.append(&b);
            }
            Note(text) => all.append(&gtk::Label::builder().label(*text).wrap(true).max_width_chars(44).xalign(0.0).margin_top(6).css_classes(["dim", "small-text"]).build()),
            Tab(_) | When(..) => {}
        }
        i += p.start(app).len();
    }
    set.show();
    let body: gtk::Widget = if pages.is_empty() {
        body.upcast()
    } else {
        let book = gtk::Notebook::new();
        for (name, page) in pages {
            page.add_css_class("page");
            book.append_page(&page, Some(&gtk::Label::new(Some(name))));
        }
        book.upcast()
    };
    let (begin, last) = (numbers.first().cloned(), app.clone());
    // Too tall for a small screen, it scrolls: OK has to stay in reach.
    let screen = app.win.surface().and_then(|s| s.display().monitor_at_surface(&s)).map_or(i32::MAX, |m| m.geometry().height());
    let body: gtk::Widget = if body.measure(gtk::Orientation::Vertical, -1).1 < screen - BESIDES {
        body
    } else {
        gtk::ScrolledWindow::builder()
            .child(&body)
            .hscrollbar_policy(gtk::PolicyType::Never)
            // One that comes only when needed isn't counted in the width.
            .vscrollbar_policy(gtk::PolicyType::Always)
            .overlay_scrolling(false)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .max_content_height(screen - BESIDES)
            .build()
            .upcast()
    };
    let win = trial.window(kind.name, &body, &[], move || {
        numbers.iter().for_each(|n| n.update());
        last.effect_values.borrow_mut().insert(kind.id, set.values.borrow().clone());
    });
    win.present();
    begin.iter().for_each(first);
    true
}

/// The last one once more, as it was set, without asking.
pub fn repeat(app: &Rc<App>) {
    let last = app.last_effect.borrow().as_ref().map(|e| e.again());
    if let (Some(e), Some(t)) = (last, Trial::effect(app)) {
        t.at_once(e);
    }
}
