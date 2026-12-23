//! OFF: a list of points and a list of faces, as text.

use super::{number, shade, whole, words, Look, Model, More, Px};
use crate::effect::Stop;

pub fn read(d: &[u8], stop: &Stop) -> Result<Model, String> {
    let mut lines = super::lines(d).peekable();
    let first = lines.peek().copied().unwrap_or_default();
    let mut w = words(first);
    let head = w.next().unwrap_or_default();
    if !head.to_ascii_uppercase().ends_with(b"OFF") {
        return Err("this isn't an OFF file".into());
    }
    if first.to_ascii_uppercase().ends_with(b"BINARY") {
        return Err("OFF files that aren't text can't be opened".into());
    }
    let kind = head.to_ascii_uppercase();
    let has = |c: u8| kind[..kind.len() - 3].contains(&c);
    // Between the place and the color: a direction, if it has them.
    let skip = 3 + has(b'4') as usize + 3 * has(b'N') as usize;
    let colored = has(b'C');
    // The numbers can stand in the first line or in the next.
    let mut counts: Vec<i64> = w.filter_map(whole).collect();
    lines.next();
    if counts.len() < 2 {
        counts = words(lines.next().unwrap_or_default()).filter_map(whole).collect();
    }
    let (Some(points), Some(faces)) = (counts.first().copied(), counts.get(1).copied()) else { return Err("the file is damaged".into()) };
    let mut m = Model { looks: vec![Look::default()], ..Model::default() };
    // Whole numbers go to 255, those with a point to 1.
    let color = |v: &[&[u8]]| -> Option<Px> {
        let c = [number(v.first()?)?, number(v.get(1)?)?, number(v.get(2)?)?];
        Some(if v.iter().any(|w| w.contains(&b'.')) { shade(c) } else { shade(c.map(|c| c / 255.0)) })
    };
    let mut colors = vec![];
    let mut v = vec![];
    for _ in 0..points {
        let Some(l) = lines.next() else { break };
        let all: Vec<&[u8]> = words(l).collect();
        v.clear();
        v.extend(all.iter().map(|w| number(w).unwrap_or(f32::NAN)));
        v.resize(v.len().max(3), f32::NAN);
        let k = if has(b'4') && v.len() > 3 && v[3] != 0.0 { v[3] } else { 1.0 };
        m.points.push([v[0] / k, v[1] / k, v[2] / k]);
        if colored {
            colors.push(all.get(skip..).and_then(color).unwrap_or(super::WHITE));
        }
    }
    for i in 0..faces {
        if i % 65536 == 0 && stop.on() {
            return Err("stopped".into());
        }
        let Some(l) = lines.next() else { break };
        let mut w = words(l);
        let n = w.next().and_then(whole).unwrap_or(0).clamp(0, 1 << 20) as usize;
        let p: Vec<u32> = w.by_ref().take(n).map(|x| whole(x).and_then(|x| u32::try_from(x).ok()).unwrap_or(u32::MAX)).collect();
        if p.len() < 3 {
            continue;
        }
        let rest: Vec<&[u8]> = w.collect();
        let own = color(&rest);
        let more = |c: [usize; 3]| More { tint: own.map(|o| [o; 3]).or_else(|| colored.then(|| c.map(|i| colors.get(p[i] as usize).copied().unwrap_or(super::WHITE)))), ..More::default() };
        m.polygon(&p, 0, more);
    }
    if m.faces.is_empty() {
        return Err("there are no surfaces in it".into());
    }
    if !m.tints.is_empty() {
        m.looks[0].color = Some(super::WHITE);
    }
    Ok(m)
}
