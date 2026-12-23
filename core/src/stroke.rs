//! Lines with a width: dashes, arrow heads and round ends, turned into outlines to fill.

use crate::geom::{pt, Pt};
use crate::selection::{cooked, raw, union};
use i_overlay::mesh::stroke::offset::StrokeOffset;
use i_overlay::mesh::style::{LineCap, LineJoin, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dash {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
    DashDotDot,
}

impl Dash {
    pub const ALL: [Dash; 5] = [Dash::Solid, Dash::Dash, Dash::Dot, Dash::DashDot, Dash::DashDotDot];

    pub fn label(self) -> &'static str {
        match self {
            Dash::Solid => "Solid",
            Dash::Dash => "Dashes",
            Dash::Dot => "Dots",
            Dash::DashDot => "Dash, dot",
            Dash::DashDotDot => "Dash, dot, dot",
        }
    }

    /// Line, gap, line, gap…, in widths of the line.
    fn runs(self) -> &'static [f64] {
        match self {
            Dash::Solid => &[],
            Dash::Dash => &[3.0, 1.0],
            Dash::Dot => &[1.0, 1.0],
            Dash::DashDot => &[3.0, 1.0, 1.0, 1.0],
            Dash::DashDotDot => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        }
    }
}

/// How a line ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cap {
    #[default]
    Flat,
    Arrow,
    FilledArrow,
    Round,
}

impl Cap {
    pub const ALL: [Cap; 4] = [Cap::Flat, Cap::Arrow, Cap::FilledArrow, Cap::Round];

    pub fn label(self) -> &'static str {
        match self {
            Cap::Flat => "Flat",
            Cap::Arrow => "Arrow",
            Cap::FilledArrow => "Filled arrow",
            Cap::Round => "Rounded",
        }
    }
}

pub fn length(path: &[Pt]) -> f64 {
    path.windows(2).map(|w| w[0].dist(w[1])).sum()
}

/// The part of a path between two distances along it.
fn part(path: &[Pt], from: f64, to: f64) -> Vec<Pt> {
    let mut out = vec![];
    let mut at = 0.0;
    for w in path.windows(2) {
        let len = w[0].dist(w[1]);
        let end = at + len;
        if len > 0.0 && end > from && at < to {
            if out.is_empty() {
                out.push(w[0].lerp(w[1], ((from - at) / len).max(0.0)));
            }
            out.push(w[0].lerp(w[1], ((to - at) / len).min(1.0)));
        }
        at = end;
    }
    out
}

/// Straight bits short enough to pass for round at this radius.
fn round_step(r: f64) -> f64 {
    (0.4 / r.max(0.1)).sqrt().clamp(0.04, 0.7)
}

/// What to fill to draw `path` this wide. `round` takes the corners round instead of pointed.
pub fn outline(path: &[Pt], closed: bool, width: f64, dash: Dash, caps: (Cap, Cap), round: bool) -> Vec<Vec<Pt>> {
    let mut line = path.to_vec();
    line.dedup_by(|a, b| a.dist(*b) < 1e-6);
    if closed && line.len() > 1 && line[0].dist(line[line.len() - 1]) < 1e-6 {
        line.pop();
    }
    if line.len() < 2 || width <= 0.0 {
        return vec![];
    }
    let mut heads: Vec<Vec<Pt>> = vec![];
    if !closed {
        let full = length(&line);
        let both = matches!(caps.0, Cap::Arrow | Cap::FilledArrow) && matches!(caps.1, Cap::Arrow | Cap::FilledArrow);
        let room = if both { full / 2.0 } else { full };
        // Both from the line as it was, so that one head doesn't bend the other.
        let back: Vec<Pt> = line.iter().rev().copied().collect();
        let (a, b) = (head(caps.0, &back, width, room), head(caps.1, &line, width, room));
        let (from, to) = (a.as_ref().map_or(0.0, |h| h.1), full - b.as_ref().map_or(0.0, |h| h.1));
        heads.extend(a.into_iter().chain(b).flat_map(|h| h.0));
        line = part(&line, from, to);
    }
    let join = if round { LineJoin::Round(round_step(width / 2.0)) } else { LineJoin::Miter(0.35) };
    let cap = |c: Cap| if c == Cap::Round { LineCap::Round(round_step(width / 2.0)) } else { LineCap::Butt };
    let style = || StrokeStyle::new(width).line_join(join.clone());
    let mut shapes = vec![];
    if line.len() >= 2 {
        if dash == Dash::Solid {
            let s = style().start_cap(cap(caps.0)).end_cap(cap(caps.1));
            shapes = cooked(raw(&[line]).stroke(s, closed));
        } else {
            if closed {
                line.push(line[0]);
            }
            let dashes = dashed(&line, dash, width.max(1.0));
            let n = dashes.len();
            let mut ends = vec![];
            // Only the first and the last dash have the line's own ends.
            for (i, d) in dashes.into_iter().enumerate() {
                let s = style().start_cap(cap(if i == 0 { caps.0 } else { Cap::Flat })).end_cap(cap(if i + 1 == n { caps.1 } else { Cap::Flat }));
                ends.extend(cooked(raw(&[d]).stroke(s, false)));
            }
            shapes = if round { union(&ends) } else { ends };
        }
    }
    if heads.is_empty() {
        return shapes;
    }
    // Each the same way round as the line's own outline, or where they overlap they'd cancel out.
    for h in heads {
        shapes.extend(union(&[h]));
    }
    union(&shapes)
}

fn dashed(line: &[Pt], dash: Dash, unit: f64) -> Vec<Vec<Pt>> {
    let full = length(line);
    let runs = dash.runs();
    let (mut at, mut i, mut out) = (0.0, 0, vec![]);
    // A very long thin line isn't worth a million dashes.
    let unit = unit.max(full / 200_000.0);
    while at < full {
        let n = runs[i % runs.len()] * unit;
        if i % 2 == 0 {
            let d = part(line, at, (at + n).min(full));
            if d.len() >= 2 {
                out.push(d);
            }
        }
        at += n;
        i += 1;
    }
    out
}

/// An arrow head at the end of `path`, its point exactly there, and how much of the line it replaces.
fn head(cap: Cap, path: &[Pt], width: f64, room: f64) -> Option<(Vec<Vec<Pt>>, f64)> {
    if !matches!(cap, Cap::Arrow | Cap::FilledArrow) {
        return None;
    }
    let tip = *path.last()?;
    let long = (width * 3.0 + 4.0).min(room);
    let wide = long * 0.5;
    // The way it points is where the line comes from that far back, so it sits well on a curve.
    let full = length(path);
    let from = *part(path, full - long, full).first()?;
    let d = from.dist(tip);
    if d < 1e-6 {
        return None;
    }
    let u = pt((tip.x - from.x) / d, (tip.y - from.y) / d);
    let at = |back: f64, side: f64| pt(tip.x - u.x * back - u.y * side, tip.y - u.y * back + u.x * side);
    if cap == Cap::FilledArrow {
        return Some((vec![vec![at(0.0, 0.0), at(long, wide), at(long, -wide)]], (long - 0.5).max(0.0)));
    }
    // Two strokes that meet in a point, as thick as the line.
    let slope = (wide / long).atan();
    let deep = width / slope.sin();
    let (dx, dy) = (slope.sin() * width, slope.cos() * width);
    let ring = vec![at(0.0, 0.0), at(long, wide), at(long + dx, wide - dy), at(deep, 0.0), at(long + dx, -wide + dy), at(long, -wide)];
    Some((vec![ring], (deep - 0.5).clamp(0.0, room)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::Mask;
    use crate::geom::Rect;

    fn area(rings: &[Vec<Pt>]) -> f64 {
        let m = Mask::fill(rings, Rect::sized(400, 400), true);
        (0..400).flat_map(|y| (0..400).map(move |x| (x, y))).map(|(x, y)| m.get(x, y) as f64 / 255.0).sum()
    }

    #[test]
    fn widths_dashes_and_ends() {
        let line = [pt(100.0, 100.0), pt(300.0, 100.0)];
        let go = |d, caps| area(&outline(&line, false, 10.0, d, caps, true));
        let flat = (Cap::Flat, Cap::Flat);
        assert!((go(Dash::Solid, flat) - 2000.0).abs() < 1.0);
        // Three parts line, one part gap.
        assert!((go(Dash::Dash, flat) - 1500.0).abs() < 5.0, "{}", go(Dash::Dash, flat));
        assert!((go(Dash::Dot, flat) - 1000.0).abs() < 5.0);
        // A round end adds half a circle.
        let round = go(Dash::Solid, (Cap::Round, Cap::Round));
        assert!((round - 2000.0 - 78.5).abs() < 2.0, "{round}");
        // An arrow never goes past where the line ends.
        for c in [Cap::Arrow, Cap::FilledArrow] {
            let o = outline(&line, false, 10.0, Dash::Solid, (c, c), true);
            let m = Mask::fill(&o, Rect::sized(400, 400), true);
            assert!(m.area.x0 == 100 && m.area.x1 == 300 && m.area.h() >= 33, "{c:?} {:?}", m.area);
            assert_eq!(m.get(200, 100), 255);
        }
    }

    #[test]
    fn closed_corners_are_sharp() {
        let sq = [pt(100.0, 100.0), pt(200.0, 100.0), pt(200.0, 200.0), pt(100.0, 200.0)];
        let o = outline(&sq, true, 10.0, Dash::Solid, Default::default(), false);
        let m = Mask::fill(&o, Rect::sized(400, 400), true);
        assert_eq!((m.area, m.get(95, 95), m.get(204, 204), m.get(150, 150)), (Rect::new(95, 95, 205, 205), 255, 255, 0));
        assert!(area(&outline(&sq, true, 10.0, Dash::Dash, Default::default(), false)) < 3100.0);
        assert!(outline(&[pt(1.0, 1.0)], false, 5.0, Dash::Solid, Default::default(), true).is_empty());
    }
}
