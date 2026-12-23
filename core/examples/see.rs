//! Draws 3D models: see OUT.png W H TURN TILT FILE [smooth|flat|perspective|outline=N|plain|group=N]...
use std::{path::Path, time::Instant};
use thrivepaint_core::{document::{Document, Layer}, effect::Stop, files, model::{self, see::{draw, Eye, Style}, Up}, raster::Raster};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [out, w, h, turn, tilt, file, more @ ..] = &a[..] else { return eprintln!("see OUT.png W H TURN TILT FILE [..]") };
    let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
    let (stop, t) = (Stop::default(), Instant::now());
    let s = match model::open(Path::new(file), &stop) {
        Ok(s) => s,
        Err(e) => return println!("{file}: {e}"),
    };
    let read = t.elapsed();
    let has = |k: &str| more.iter().any(|m| m == k);
    let value = |k: &str| more.iter().find_map(|m| m.strip_prefix(k)?.strip_prefix('=')?.parse::<f32>().ok());
    let up = if has("y") { Up::Y } else if has("z") { Up::Z } else { s.up };
    let mut eye = Eye { turn: turn.parse().unwrap(), tilt: tilt.parse().unwrap(), roll: value("roll").unwrap_or(0.0), lamp: value("lamp").unwrap_or(0.0), mirror: has("mirror"), up, perspective: has("perspective"), zoom: 1.0, shift: (0.0, 0.0) };
    let part = s.part(value("group").map(|g| g as usize));
    eye.fit(&s, &part, (w as f32, h as f32));
    let style = Style { color: [200, 200, 200, 255], own_colors: !has("plain"), smooth: !has("flat"), outline: value("outline").unwrap_or(0.0) };
    let t = Instant::now();
    let px = draw(&s, &part, &eye, &style, (w, h), value("fine").unwrap_or(4.0) as u32, &stop).unwrap();
    println!("{:>9} triangles, read {:>5} ms, drawn {:>4} ms, {:?} {}, colored {}, groups {}, missing {:?}  {}", s.triangles(), read.as_millis(), t.elapsed().as_millis(), part.size, s.unit, s.colored(), s.groups.len(), s.missing, file.rsplit('/').next().unwrap());
    let px: Vec<_> = if has("white") { px.iter().map(|p| std::array::from_fn(|i| if i == 3 { 255 } else { ((p[i] as u32 * p[3] as u32 + 255 * (255 - p[3] as u32)) / 255) as u8 })).collect() } else { px };
    let doc = Document::of(w, h, vec![Layer::new("Model", Raster::from_pixels(w, h, &px))]);
    files::save(&doc, Path::new(out), files::Kind::Png, &files::Options::of(files::Kind::Png)).unwrap();
}
