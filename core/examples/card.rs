//! The effects the graphics card makes, timed there and on the processor, on a big picture:
//! `./build.sh cargo run --release --features gpu --example card -- [width height] [cpu]`.
use std::time::{Duration, Instant};
use thrivepaint_core::{adjust::Subject, card, document::*, effect::{Edge, Effect, Pattern, Stop, Waveform, Waves}, raster::Raster};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: u32| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(or);
    let (w, h) = (number(0, 8000), number(1, 6000));
    let cpu = args.iter().any(|a| a == "cpu");
    let px: Vec<[u8; 4]> = (0..w * h).map(|i| [((i % w) / 31 * 3) as u8, ((i / w) / 23) as u8, (i.wrapping_mul(2654435761) >> 28) as u8, 255]).collect();
    let doc = Document::of(w, h, vec![Layer::new("Background", Raster::from_pixels(w, h, &px))]);
    let s = Subject::of(&doc);
    let t = Instant::now();
    let name = card::name();
    println!("{w} x {h}; the graphics card: {} ({:.0} ms to open)", name.as_deref().unwrap_or("none"), t.elapsed().as_secs_f64() * 1000.0);
    let c = (0.0, 0.0);
    let waves = |pattern, amplitude, length| Effect::Waves(Waves { pattern, form: Waveform::Sine, amplitude, length, lobes: 6.0, damping: 0.0, angle: 0.0, phase: 0.0, center: c, edge: Edge::Mirror });
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!("{:>10} {:>10} {:>10}", "first", "card", "processor");
    for e in [
        Effect::Fragment { count: 4, distance: 8.0, rotation: 0.0 },
        Effect::Fragment { count: 50, distance: 100.0, rotation: 0.0 },
        Effect::Motion { angle: 25.0, distance: 10.0, centered: true, edge: Edge::Clamp },
        Effect::Motion { angle: 25.0, distance: 250.0, centered: true, edge: Edge::Clamp },
        Effect::Radial { angle: 2.0, center: c },
        Effect::Radial { angle: 180.0, center: c },
        Effect::Zoom { distance: 1.25, focus: 2.0, center: c },
        Effect::Zoom { distance: 4.0, focus: 0.0, center: c },
        Effect::Bulge { amount: 0.45, center: c, edge: Edge::Clamp },
        Effect::Dents { scale: 25.0, refraction: 50.0, detail: 10.0, turbulence: 10.0, angle: 0.0, seed: 1 },
        Effect::Dents { scale: 200.0, refraction: 200.0, detail: 100.0, turbulence: 100.0, angle: 0.0, seed: 1 },
        Effect::PolarInversion { amount: 1.0, center: c, edge: Edge::Mirror },
        Effect::PolarInversion { amount: 4.0, center: c, edge: Edge::Mirror },
        Effect::Spherize { amount: 50.0, radius: 100.0, center: c, edge: Edge::Clamp },
        Effect::TileReflection { angle: 30.0, size: 40.0, curvature: 8.0, center: c, edge: Edge::Mirror },
        Effect::TileReflection { angle: 30.0, size: 2.0, curvature: 100.0, center: c, edge: Edge::Mirror },
        Effect::Twist { amount: 30.0, size: 1.0, center: c },
        Effect::Twist { amount: 200.0, size: 2.0, center: c },
        waves(Pattern::Linear, 10.0, 10.0),
        waves(Pattern::Spiral, 100.0, 1.0),
    ] {
        let run = || {
            let t = Instant::now();
            drop(s.affected(&e, &Stop::default()));
            t.elapsed()
        };
        let (first, then) = (run(), run());
        let off = if cpu { format!("{:>10.0}", ms(card::without_card(run))) } else { String::new() };
        println!("{:>10.0} {:>10.0} {off}  {e:?}", ms(first), ms(then));
    }
}
