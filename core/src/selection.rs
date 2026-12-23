//! What is selected, kept as outlines rather than pixels: they can be joined, cut, moved,
//! turned and scaled without getting rougher each time.

use crate::coverage::Mask;
use crate::flood::Found;
use crate::geom::{pt, Affine, Pt, Rect};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;
use std::sync::OnceLock;

/// What a new selection does with the one that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Combine {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
    Invert,
}

impl Combine {
    pub const ALL: [Combine; 5] = [Combine::Replace, Combine::Add, Combine::Subtract, Combine::Intersect, Combine::Invert];

    pub fn label(self) -> &'static str {
        match self {
            Combine::Replace => "Replace",
            Combine::Add => "Add (union)",
            Combine::Subtract => "Exclude",
            Combine::Intersect => "Intersect",
            Combine::Invert => "Invert (\"xor\")",
        }
    }
}

#[derive(Debug)]
pub struct Selection {
    contours: Vec<Vec<Pt>>,
    smooth: bool,
    /// The picture's size: nothing outside it counts as selected.
    clip: Rect,
    mask: OnceLock<Mask>,
}

pub(crate) type Raw = Vec<Vec<[f64; 2]>>;

pub(crate) fn raw(contours: &[Vec<Pt>]) -> Raw {
    contours.iter().map(|c| c.iter().map(|p| [p.x, p.y]).collect()).collect()
}

/// The joining works on a fine grid, so whole numbers can come back a hair off; put them back.
pub(crate) fn cooked(shapes: Vec<Raw>) -> Vec<Vec<Pt>> {
    let snap = |v: f64| {
        let near = (v * 8.0).round() / 8.0;
        if (near - v).abs() < 1e-3 { near } else { v }
    };
    shapes.into_iter().flatten().map(|c| c.into_iter().map(|[x, y]| pt(snap(x), snap(y))).collect()).collect()
}

/// Several filled outlines made into one that nowhere crosses itself.
pub fn union(contours: &[Vec<Pt>]) -> Vec<Vec<Pt>> {
    cooked(raw(contours).simplify_shape(FillRule::NonZero))
}

impl Selection {
    /// From any outlines, also ones that cross themselves (a lasso). `None` when nothing is inside.
    pub fn new(contours: Vec<Vec<Pt>>, clip: Rect, smooth: bool) -> Option<Selection> {
        let shapes = raw(&contours).simplify_shape(FillRule::EvenOdd);
        Selection::clean(cooked(shapes), clip, smooth)
    }

    fn clean(contours: Vec<Vec<Pt>>, clip: Rect, smooth: bool) -> Option<Selection> {
        let contours: Vec<_> = contours.into_iter().filter(|c| c.len() >= 3).collect();
        (!contours.is_empty()).then(|| Selection { contours, smooth, clip, mask: OnceLock::new() })
    }

    /// From pixels that were looked up one by one.
    pub fn found(f: &Found, clip: Rect) -> Option<Selection> {
        let s = Selection::clean(f.contours(), clip, false)?;
        // The pixels are known already.
        let _ = s.mask.set(f.mask(false));
        Some(s)
    }

    /// How many corners its outline has.
    pub fn corners(&self) -> usize {
        self.contours.iter().map(Vec::len).sum()
    }

    pub fn rect(r: Rect, clip: Rect) -> Option<Selection> {
        Selection::new(vec![rect_outline(r)], clip, true)
    }

    pub fn contours(&self) -> &[Vec<Pt>] {
        &self.contours
    }

    pub fn smooth(&self) -> bool {
        self.smooth
    }

    /// How much of every pixel is selected.
    /// The same outline, its edge antialiased or in whole pixels.
    pub fn with_quality(&self, smooth: bool) -> Selection {
        Selection { contours: self.contours.clone(), smooth, clip: self.clip, mask: OnceLock::new() }
    }

    /// Every corner on a pixel's corner: then antialiasing changes nothing.
    pub fn on_pixels(&self) -> bool {
        self.contours.iter().flatten().all(|p| p.x.fract() == 0.0 && p.y.fract() == 0.0)
    }

    pub fn mask(&self) -> &Mask {
        self.mask.get_or_init(|| Mask::fill(&self.contours, self.clip, self.smooth))
    }

    /// The selection's own size, also where it sticks out of the picture.
    pub fn bounds(&self) -> Rect {
        Rect::around(self.contours.iter().flatten().copied())
    }

    /// The exact corners, not rounded to pixels.
    pub fn extent(&self) -> (Pt, Pt) {
        let (mut a, mut b) = (pt(f64::MAX, f64::MAX), pt(f64::MIN, f64::MIN));
        for p in self.contours.iter().flatten() {
            a = pt(a.x.min(p.x), a.y.min(p.y));
            b = pt(b.x.max(p.x), b.y.max(p.y));
        }
        (a, b)
    }

    pub fn combine(old: Option<&Selection>, new: Option<Selection>, how: Combine, clip: Rect) -> Option<Selection> {
        let Some(old) = old else {
            return match how {
                // Cutting from nothing, or keeping what both have of nothing, is nothing.
                Combine::Subtract | Combine::Intersect => None,
                _ => new,
            };
        };
        let keep = || Selection::clean(old.contours.clone(), clip, old.smooth);
        let Some(new) = new else {
            return if matches!(how, Combine::Replace | Combine::Intersect) { None } else { keep() };
        };
        let rule = match how {
            Combine::Replace => return Some(new),
            Combine::Add => OverlayRule::Union,
            Combine::Subtract => OverlayRule::Difference,
            Combine::Intersect => OverlayRule::Intersect,
            Combine::Invert => OverlayRule::Xor,
        };
        // So many corners can only be pixels: joining those as pixels is much faster.
        if old.corners() + new.corners() > 100_000 {
            let (a, b) = (old.mask(), new.mask());
            let hit = |x, y| {
                let (a, b) = (a.get(x, y) >= 128, b.get(x, y) >= 128);
                match how {
                    Combine::Add => a || b,
                    Combine::Subtract => a && !b,
                    Combine::Intersect => a && b,
                    _ => a != b,
                }
            };
            return Selection::found(&Found::those(clip, hit), clip);
        }
        let shapes = raw(&old.contours).overlay(&raw(&new.contours), rule, FillRule::EvenOdd);
        Selection::clean(cooked(shapes), clip, new.smooth)
    }

    /// Everything that isn't selected.
    pub fn inverted(&self) -> Option<Selection> {
        let all = Selection::rect(self.clip, self.clip)?;
        let inside = Selection::clean(self.contours.clone(), self.clip, self.smooth);
        let mut s = Selection::combine(Some(&all), inside, Combine::Subtract, self.clip)?;
        s.smooth = self.smooth;
        Some(s)
    }

    pub fn moved(&self, by: Affine) -> Option<Selection> {
        let flipped = by.a * by.d - by.b * by.c < 0.0;
        let turn = |c: &Vec<Pt>| {
            let mut v: Vec<Pt> = c.iter().map(|p| by.apply(*p)).collect();
            if flipped {
                v.reverse();
            }
            v
        };
        Selection::clean(self.contours.iter().map(turn).collect(), self.clip, self.smooth)
    }

    /// The same selection in a picture of another size.
    pub fn reclipped(&self, clip: Rect) -> Option<Selection> {
        Selection::clean(self.contours.clone(), clip, self.smooth)
    }

    /// How much of the picture it covers, in square pixels: a pixel half in counts as half.
    pub fn area(&self) -> f64 {
        let (a, b) = self.extent();
        let c = self.clip;
        let within = a.x >= c.x0 as f64 && a.y >= c.y0 as f64 && b.x <= c.x1 as f64 && b.y <= c.y1 as f64;
        let cut;
        let contours = if within {
            &self.contours
        } else {
            cut = cooked(raw(&self.contours).overlay(&raw(&[rect_outline(c)]), OverlayRule::Intersect, FillRule::EvenOdd));
            &cut
        };
        // A hole goes round the other way, so it takes itself off.
        let signed = |c: &Vec<Pt>| (0..c.len()).map(|i| {
            let (p, q) = (c[i], c[(i + 1) % c.len()]);
            p.x * q.y - q.x * p.y
        }).sum::<f64>() / 2.0;
        contours.iter().map(signed).sum::<f64>().abs()
    }
}

// ---- on the clipboard ----

impl Selection {
    /// As Paint.NET puts a selection on the clipboard (Edit > Copy Selection): JSON, with a string of x,y
    /// pairs for each outline that ends where it began. Its numbers are 32-bit, written out to the last digit.
    pub fn to_text(&self) -> String {
        let n = |v: f64| {
            let v = v as f32 as f64;
            if v == 0.0 { "0".to_string() } else { v.to_string() }
        };
        let lines: Vec<String> = self
            .contours
            .iter()
            .map(|c| {
                // From the top left corner, as Paint.NET's start.
                let first = (0..c.len()).min_by(|&a, &b| (c[a].y, c[a].x).partial_cmp(&(c[b].y, c[b].x)).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
                let round = c[first..].iter().chain(&c[..first]).chain(c.get(first));
                format!("    \"{}\"", round.map(|p| format!("{},{}", n(p.x), n(p.y))).collect::<Vec<_>>().join(","))
            })
            .collect();
        format!("{{\n  \"polygonList\": [\n{}\n  ]\n}}", lines.join(",\n"))
    }

    /// The outlines in such text, if it is that.
    pub fn outlines_of(text: &str) -> Option<Vec<Vec<Pt>>> {
        let at = text.find("\"polygonList\"")?;
        let mut s = text[at + 13..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('[')?.trim_start();
        let mut all = vec![];
        while !s.starts_with(']') {
            let r = s.strip_prefix('"')?;
            let end = r.find('"')?;
            let v: Vec<f64> = r[..end].split(',').map(|v| v.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(-1e7, 1e7))).collect::<Option<_>>()?;
            if v.len() % 2 != 0 {
                return None;
            }
            let mut c: Vec<Pt> = v.chunks(2).map(|p| pt(p[0], p[1])).collect();
            if c.len() > 1 && c.first() == c.last() {
                c.pop();
            }
            if c.len() >= 3 {
                all.push(c);
            }
            s = r[end + 1..].trim_start();
            s = match s.strip_prefix(',') {
                Some(more) => more.trim_start(),
                None if s.starts_with(']') => s,
                None => return None,
            };
        }
        (!all.is_empty()).then_some(all)
    }
}

pub fn rect_outline(r: Rect) -> Vec<Pt> {
    let (a, b, c, d) = (r.x0 as f64, r.y0 as f64, r.x1 as f64, r.y1 as f64);
    vec![pt(a, b), pt(c, b), pt(c, d), pt(a, d)]
}

pub fn ellipse_outline(a: Pt, b: Pt) -> Vec<Pt> {
    let (c, rx, ry) = (a.mid(b), (b.x - a.x).abs() / 2.0, (b.y - a.y).abs() / 2.0);
    // Enough corners that the straight bits stay within a hundredth of a pixel of the curve.
    let n = ((rx.max(ry).max(1.0) * 100.0).sqrt() * 2.3).ceil().clamp(16.0, 4000.0) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / n as f64 * std::f64::consts::TAU;
            pt(c.x + rx * t.cos(), c.y + ry * t.sin())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Rect = Rect::sized(100, 100);

    fn sel(r: Rect) -> Option<Selection> {
        Selection::rect(r, ALL)
    }

    fn count(s: &Option<Selection>) -> usize {
        let Some(s) = s else { return 0 };
        (0..100).flat_map(|y| (0..100).map(move |x| (x, y))).filter(|(x, y)| s.mask().get(*x, *y) == 255).count()
    }

    #[test]
    fn joining() {
        let a = sel(Rect::new(10, 10, 30, 30));
        let with = |how| Selection::combine(a.as_ref(), sel(Rect::new(20, 20, 40, 40)), how, ALL);
        assert_eq!(count(&with(Combine::Replace)), 400);
        assert_eq!(count(&with(Combine::Add)), 700);
        assert_eq!(count(&with(Combine::Subtract)), 300);
        assert_eq!(count(&with(Combine::Intersect)), 100);
        assert_eq!(count(&with(Combine::Invert)), 600);
        assert_eq!(count(&a.as_ref().unwrap().inverted()), 9600);
        // A hole in the middle stays one, also when it is all turned over.
        let ring = Selection::combine(a.as_ref(), sel(Rect::new(15, 15, 25, 25)), Combine::Subtract, ALL);
        assert_eq!(count(&ring), 300);
        assert_eq!(count(&ring.as_ref().unwrap().inverted()), 9700);
        let flip = Affine::translate(-20.0, -20.0).then(Affine::scale(-1.0, 1.0)).then(Affine::translate(50.0, 50.0));
        assert_eq!(count(&ring.unwrap().moved(flip)), 300);
    }

    #[test]
    fn on_the_clipboard() {
        // Word for word as Paint.NET 5.2 wrote a rectangle.
        let s = sel(Rect::new(10, 20, 31, 41)).unwrap();
        assert_eq!(s.to_text(), "{\n  \"polygonList\": [\n    \"10,20,31,20,31,41,10,41,10,20\"\n  ]\n}");
        let back = Selection::outlines_of(&s.to_text()).unwrap();
        assert_eq!(count(&Selection::new(back, ALL, false)), 21 * 21);
        // A curve's points are 32-bit numbers.
        let round = Selection::new(vec![ellipse_outline(pt(30.3, 30.0), pt(70.0, 50.0))], ALL, true).unwrap();
        let text = round.to_text();
        assert!(text.contains('.') && text.split(['"', ',']).filter_map(|v| v.parse::<f64>().ok()).all(|v| v as f32 as f64 == v));
        assert_eq!(Selection::outlines_of(&text).unwrap()[0].len(), round.contours()[0].len());
        assert_eq!(Selection::outlines_of("{\"polygonList\":[\"332.069580078125,1,5,1,5,9\",\"0,0,1,0,1,1,0,1\"]}").unwrap().len(), 2);
        // Anything else isn't a selection.
        for not in ["", "hello", "{\"polygonList\": []}", "{\"polygonList\": [\"1,2,3\"]}", "{\"polygonList\": [\"1,2,x,4,5,6\"]}", "{\"polygonList\": [\"1,1,2,2\"]}", "{\"polygonList\": [\"0,0,1,0,1,1\" \"2,2,3,3,4,2\"]}"] {
            assert!(Selection::outlines_of(not).is_none(), "{not}");
        }
    }

    #[test]
    fn crossing_lasso_and_round() {
        // A figure of eight: both loops count.
        let s = Selection::new(vec![vec![pt(0.0, 0.0), pt(40.0, 40.0), pt(40.0, 0.0), pt(0.0, 40.0)]], ALL, true).unwrap();
        assert!(s.mask().get(2, 20) == 255 && s.mask().get(37, 20) == 255 && s.mask().get(20, 5) == 0);
        let e = Selection::new(vec![ellipse_outline(pt(10.0, 10.0), pt(90.0, 90.0))], ALL, true).unwrap();
        let area: f64 = (0..100).flat_map(|y| (0..100).map(move |x| (x, y))).map(|(x, y)| e.mask().get(x, y) as f64 / 255.0).sum();
        assert!((area - std::f64::consts::PI * 1600.0).abs() < 3.0, "{area}");
    }

    #[test]
    fn area() {
        let a = sel(Rect::new(10, 10, 30, 30)).unwrap();
        assert_eq!(a.area(), 400.0);
        let ring = Selection::combine(Some(&a), sel(Rect::new(15, 15, 25, 25)), Combine::Subtract, ALL).unwrap();
        assert_eq!(ring.area(), 300.0);
        assert_eq!(ring.inverted().unwrap().area(), 9700.0);
        // Found pixel by pixel, with a hole.
        let found = Found::those(ALL, |x, y| (10..30).contains(&x) && (10..30).contains(&y) && !((15..25).contains(&x) && (15..25).contains(&y)));
        assert_eq!(Selection::found(&found, ALL).unwrap().area(), 300.0);
        let eight = Selection::new(vec![vec![pt(0.0, 0.0), pt(40.0, 40.0), pt(40.0, 0.0), pt(0.0, 40.0)]], ALL, true).unwrap();
        assert!((eight.area() - 800.0).abs() < 1e-6, "{}", eight.area());
        let e = Selection::new(vec![ellipse_outline(pt(10.0, 10.0), pt(90.0, 90.0))], ALL, true).unwrap();
        assert!((e.area() - std::f64::consts::PI * 1600.0).abs() < 2.0, "{}", e.area());
        // Only what is in the picture.
        assert_eq!(Selection::rect(Rect::new(-50, -50, 50, 50), ALL).unwrap().area(), 2500.0);
    }

    #[test]
    fn sticking_out_is_kept_but_not_selected() {
        let s = Selection::rect(Rect::new(-50, -50, 50, 50), ALL).unwrap();
        assert_eq!(count(&Some(s)), 2500);
        let s = Selection::rect(Rect::new(-50, -50, 50, 50), ALL).unwrap().moved(Affine::translate(50.0, 50.0));
        assert_eq!(count(&s), 10000);
    }
}
