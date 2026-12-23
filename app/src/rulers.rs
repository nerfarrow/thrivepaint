//! View > Pixel Grid, Rulers and the units of measurement: the lines between pixels when zoomed
//! in, the rulers along the top and the left of the canvas, and pixels, inches or centimeters in
//! the rulers and the status bar.

use crate::{canvas, icons, sheet::Sheet, view::View};
use gtk::{gdk, graphene, pango, prelude::*};
use thrivepaint_core::{geom::Rect, selection::Selection};

/// How thick a ruler is.
pub const THICK: i32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Units {
    #[default]
    Pixels,
    Inches,
    Centimeters,
}

impl Units {
    pub const ALL: [Units; 3] = [Units::Pixels, Units::Inches, Units::Centimeters];

    /// Its command.
    pub fn id(self) -> &'static str {
        match self {
            Units::Pixels => "units-px",
            Units::Inches => "units-in",
            Units::Centimeters => "units-cm",
        }
    }

    pub fn of_id(id: &str) -> Option<Units> {
        Units::ALL.into_iter().find(|u| u.id() == id)
    }

    pub fn short(self) -> &'static str {
        match self {
            Units::Pixels => "px",
            Units::Inches => "in",
            Units::Centimeters => "cm",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Units::Pixels => "Pixels",
            Units::Inches => "Inches",
            Units::Centimeters => "Centimeters",
        }
    }

    /// How many of these one pixel is, at so many pixels to an inch.
    pub fn per_pixel(self, dpi: f64) -> f64 {
        let dpi = if dpi.is_finite() && dpi > 0.0 { dpi } else { 96.0 };
        match self {
            Units::Pixels => 1.0,
            Units::Inches => 1.0 / dpi,
            Units::Centimeters => 2.54 / dpi,
        }
    }

    /// The picture's size, as the status bar shows it.
    pub fn size(self, (w, h): (f64, f64), dpi: f64) -> String {
        let k = self.per_pixel(dpi);
        match self {
            Units::Pixels => format!("{w} × {h}"),
            _ => format!("{:.2} × {:.2}", w * k, h * k),
        }
    }

    /// Where the pointer is, as the status bar shows it.
    pub fn place(self, (x, y): (i32, i32), dpi: f64) -> String {
        let k = self.per_pixel(dpi);
        match self {
            Units::Pixels => format!("{x}, {y}"),
            _ => format!("{:.2}, {:.2}", x as f64 * k, y as f64 * k),
        }
    }

    /// Where a selection is and how big, in Paint.NET's words.
    pub fn selection(self, s: &Selection, dpi: f64) -> String {
        let b = s.bounds();
        let area = s.area();
        let k = self.per_pixel(dpi);
        match self {
            Units::Pixels => format!(
                "Selection top left: {}, {}. Bounding rectangle size: {} × {}. Area: {} pixels square",
                b.x0,
                b.y0,
                b.w(),
                b.h(),
                thousands(area.round() as i64)
            ),
            _ => {
                let u = self.short();
                let name = if self == Units::Inches { "inches" } else { "centimeters" };
                let n = |v: i32| v as f64 * k;
                format!(
                    "Selection top left: {:.2}{u}, {:.2}{u}. Bounding rectangle size: {:.2}{u} × {:.2}{u}. Area: {:.2} {name} square",
                    n(b.x0),
                    n(b.y0),
                    n(b.w()),
                    n(b.h()),
                    area * k * k
                )
            }
        }
    }
}

/// 2278 as 2,278.
pub fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

// ---- the pixel grid ----

/// From this zoom on, as in Paint.NET (not below 200%).
pub const GRID_FROM: f64 = 2.0;

/// A line between every two pixels, dotted, faintly dark: one of the screen's pixels wide.
pub fn draw_grid(sheet: &Sheet, s: &gtk::Snapshot, v: &View, size: (f64, f64), doc: (f64, f64)) {
    if v.zoom < GRID_FROM - 1e-9 {
        return;
    }
    let (scale, (ox, oy)) = canvas::on_glass(sheet);
    let o = v.origin(size);
    let z = v.zoom;
    // As the picture is drawn: in the screen's own pixels.
    let edge_x = |p: i32| ((o.x + p as f64 * z + ox) * scale).round() as f32;
    let edge_y = |p: i32| ((o.y + p as f64 * z + oy) * scale).round() as f32;
    let all = Rect::sized(doc.0 as u32, doc.1 as u32);
    let shows = v.shows(size).and(all);
    if shows.is_empty() {
        return;
    }
    let dots = DOTS.with(|d| d.clone());
    s.save();
    s.translate(&graphene::Point::new(-ox as f32, -oy as f32));
    s.scale(1.0 / scale as f32, 1.0 / scale as f32);
    let (left, top, right, bottom) = (edge_x(shows.x0), edge_y(shows.y0), edge_x(shows.x1), edge_y(shows.y1));
    s.push_clip(&graphene::Rect::new((ox * scale) as f32, (oy * scale) as f32, (size.0 * scale) as f32, (size.1 * scale) as f32));
    let tile = graphene::Rect::new(0.0, 0.0, 2.0, 2.0);
    let line = |s: &gtk::Snapshot, r: graphene::Rect| {
        s.push_repeat(&r, Some(&tile));
        s.append_texture(&dots, &tile);
        s.pop();
    };
    // Where two cross it is darker, as in Paint.NET.
    for x in shows.x0 + 1..shows.x1 {
        line(s, graphene::Rect::new(edge_x(x), top, 1.0, bottom - top));
    }
    for y in shows.y0 + 1..shows.y1 {
        line(s, graphene::Rect::new(left, edge_y(y), right - left, 1.0));
    }
    s.pop();
    s.restore();
}

thread_local! {
    /// Every other one of the screen's pixels, black at an eighth.
    static DOTS: gdk::Texture = {
        let (on, off) = ([0, 0, 0, 32], [0, 0, 0, 0]);
        icons::texture(2, 2, &[on, off, off, on])
    };
}

// ---- the rulers ----

/// What a ruler shows.
pub struct Seen {
    /// Where the picture's left (or top) edge is on the ruler, and how many of its pixels one of the picture's is.
    pub start: f64,
    pub zoom: f64,
    pub units: Units,
    pub dpi: f64,
    /// Where the selection is, in the picture's pixels.
    pub band: Option<(f64, f64)>,
    /// The pixel the pointer is on.
    pub pointer: Option<f64>,
}

const BACK: gdk::RGBA = gdk::RGBA::new(0.11, 0.11, 0.11, 1.0);
const EDGE: gdk::RGBA = gdk::RGBA::new(0.2, 0.2, 0.2, 1.0);
const TICK: gdk::RGBA = gdk::RGBA::new(0.52, 0.52, 0.52, 1.0);
const WORDS: gdk::RGBA = gdk::RGBA::new(0.68, 0.68, 0.68, 1.0);

/// Labels no closer than this, in the window's pixels.
const ROOM: f64 = 50.0;
/// Ticks no closer than this.
const TICKS: f64 = 4.0;

/// How far apart the numbers are, in units, and in how many parts the space between two is cut.
pub fn steps(units: Units, per_unit: f64) -> (f64, u32) {
    // Numbers on 1, 2, 5, 10, 20, 50... of the unit, as Paint.NET's; an inch is cut in sixteenths.
    let at = |k: usize| [1.0, 2.0, 5.0][k % 3] * 10f64.powi(k as i32 / 3);
    let mut k = 0;
    while at(k) * per_unit < ROOM && k < 40 {
        k += 1;
    }
    let step = at(k);
    let parts: &[u32] = match k % 3 {
        0 if units == Units::Inches && k == 0 => &[16, 8, 4, 2, 1],
        0 => &[10, 5, 2, 1],
        1 => &[4, 2, 1],
        _ => &[5, 1],
    };
    let parts = parts.iter().copied().find(|n| step * per_unit / *n as f64 >= TICKS).unwrap_or(1);
    // A pixel is never cut.
    let parts = if units == Units::Pixels { parts.min(step as u32).max(1) } else { parts };
    (step, parts)
}

/// 0.5 as "0.5", 20 as "20".
fn number(v: f64) -> String {
    let t = format!("{:.4}", v);
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0".into() } else { t.into() }
}

/// One of the rulers: the one along the top when `across`, else the one along the left. The ticks
/// hang from the side next to the canvas.
pub fn draw_ruler(me: &Sheet, s: &gtk::Snapshot, w: f32, h: f32, across: bool, seen: Option<Seen>) {
    s.append_color(&BACK, &graphene::Rect::new(0.0, 0.0, w, h));
    let (long, thick) = if across { (w as f64, h as f64) } else { (h as f64, w as f64) };
    // Along and across the ruler, to the window.
    let bar = |s: &gtk::Snapshot, a0: f64, a1: f64, c0: f64, c1: f64, color: &gdk::RGBA| {
        let r = if across { graphene::Rect::new(a0 as f32, c0 as f32, (a1 - a0) as f32, (c1 - c0) as f32) } else { graphene::Rect::new(c0 as f32, a0 as f32, (c1 - c0) as f32, (a1 - a0) as f32) };
        s.append_color(color, &r);
    };
    bar(s, 0.0, long, thick - 1.0, thick, &EDGE);
    let Some(v) = seen else { return };
    let at = |px: f64| v.start + px * v.zoom;
    if let Some((a, b)) = v.band {
        bar(s, at(a).max(0.0), at(b).min(long), 0.0, thick - 1.0, &icons::GREEN.with_alpha(0.28));
    }
    if let Some(p) = v.pointer {
        let (a, b) = (at(p), at(p + 1.0));
        let b = b.max(a + 1.0);
        bar(s, a.round(), b.round(), 0.0, thick - 1.0, &icons::GREEN.with_alpha(0.5));
    }
    let k = v.units.per_pixel(v.dpi);
    let per_unit = v.zoom / k;
    let (step, parts) = steps(v.units, per_unit);
    let tick = step / parts as f64;
    // The units the window shows, from one end to the other.
    let (u0, u1) = ((0.0 - v.start) / per_unit, (long - v.start) / per_unit);
    let first = (u0 / tick).floor() as i64;
    let last = (u1 / tick).ceil() as i64;
    if last - first > 20_000 {
        return;
    }
    let mut font = me.pango_context().font_description().unwrap_or_default();
    font.set_size(7 * pango::SCALE);
    for i in first..=last {
        let u = i as f64 * tick;
        let x = (v.start + u * per_unit).round();
        let part = i.rem_euclid(parts as i64);
        let len = if part == 0 {
            thick - 1.0
        } else if parts % 2 == 0 && part == parts as i64 / 2 {
            thick * 0.4
        } else {
            thick * 0.2
        };
        bar(s, x, x + 1.0, thick - 1.0 - len, thick - 1.0, &TICK);
        if part == 0 {
            let text = me.create_pango_layout(Some(&number(u)));
            text.set_font_description(Some(&font));
            s.save();
            if across {
                s.translate(&graphene::Point::new(x as f32 + 3.0, 1.0));
            } else {
                // Read from the bottom up, as the ruler goes down.
                let (tw, _) = text.pixel_size();
                s.translate(&graphene::Point::new(1.0, x as f32 + 3.0 + tw as f32));
                s.rotate(-90.0);
            }
            s.append_layout(&text, &WORDS);
            s.restore();
        }
    }
}

/// The square where the rulers meet: which units they are in.
pub fn draw_corner(me: &Sheet, s: &gtk::Snapshot, w: f32, h: f32, units: Units) {
    s.append_color(&BACK, &graphene::Rect::new(0.0, 0.0, w, h));
    s.append_color(&EDGE, &graphene::Rect::new(w - 1.0, 0.0, 1.0, h));
    s.append_color(&EDGE, &graphene::Rect::new(0.0, h - 1.0, w, 1.0));
    let text = me.create_pango_layout(Some(units.short()));
    let mut font = me.pango_context().font_description().unwrap_or_default();
    font.set_size(7 * pango::SCALE);
    text.set_font_description(Some(&font));
    let (tw, th) = text.pixel_size();
    s.save();
    s.translate(&graphene::Point::new(((w - tw as f32) / 2.0).floor(), ((h - th as f32) / 2.0).floor()));
    s.append_layout(&text, &WORDS);
    s.restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_as_paint_net_has_them() {
        // At 300%: a number every 20 pixels, a tick every 5.
        assert_eq!(steps(Units::Pixels, 3.0), (20.0, 4));
        assert_eq!(steps(Units::Pixels, 1.0), (50.0, 5));
        assert_eq!(steps(Units::Pixels, 32.0), (2.0, 2));
        assert_eq!(steps(Units::Pixels, 64.0), (1.0, 1));
        // An inch at 300% and 96 DPI: 288 of the window's pixels, cut in sixteenths.
        assert_eq!(steps(Units::Inches, 288.0), (1.0, 16));
        assert_eq!(steps(Units::Inches, 96.0), (1.0, 16));
        assert_eq!(steps(Units::Inches, 300.0 / 2.54 * 2.54), (1.0, 16));
        assert_eq!(steps(Units::Inches, 9.6), (10.0, 10));
        assert_eq!(steps(Units::Centimeters, 113.4), (1.0, 10));
        assert_eq!(steps(Units::Centimeters, 37.8).0, 2.0);
        assert_eq!(number(0.5), "0.5");
        assert_eq!(number(20.0), "20");
        assert_eq!(number(-0.0), "0");
        assert_eq!(thousands(2278), "2,278");
        assert_eq!(thousands(240000), "240,000");
        assert_eq!(thousands(999), "999");
    }
}
