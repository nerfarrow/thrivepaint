//! A model laid out flat the way it is seen, to be painted on. What a tool gets is the bare colors of
//! its surface, as if they were a layer; what it changes there is lit again for the picture, and then
//! goes onto the faces that are seen. No tool has to know what it paints on.

use super::{figure::Figure, paint::{Paint, Sight}, see::{bright, dark, Bare, Seen}, P3};
use crate::{geom::{pt, Rect}, raster::{Raster, TILE}, Px};
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone)]
pub struct Front {
    /// The model with the paint it has here, drawn so.
    of: Arc<Figure>,
    /// What of the picture it touches. The lists go by rows of it.
    area: Rect,
    seen: Arc<Vec<Seen>>,
    own: Arc<Vec<Px>>,
    all: Raster,
}

/// `c` over `own`, as far as it covers it, as light.
fn over(own: Px, c: Px) -> [f32; 3] {
    let a = c[3] as f32 / 255.0;
    std::array::from_fn(|i| bright(own[i]) * (1.0 - a) + bright(c[i]) * a)
}

fn solid(c: [f32; 3]) -> Px {
    [dark(c[0]), dark(c[1]), dark(c[2]), 255]
}

impl Front {
    pub(super) fn new(of: Figure, area: Rect, bare: Bare) -> Front {
        let mut all = Raster::new(of.px().w, of.px().h);
        let wide = area.w() as usize;
        if !area.is_empty() {
            all.edit(area, |x, y, row| row.copy_from_slice(&bare.all[(y - area.y0) as usize * wide + (x - area.x0) as usize..][..row.len()]));
            all.tidy(area);
        }
        Front { of: Arc::new(of), area, seen: Arc::new(bare.seen), own: Arc::new(bare.own), all }
    }

    pub fn figure(&self) -> &Arc<Figure> {
        &self.of
    }

    /// The same model drawn better.
    pub(crate) fn looking(&self, f: &Arc<Figure>) -> Front {
        Front { of: f.clone(), ..self.clone() }
    }

    /// The colors of its surface without light: what there is to paint on. All there where anything of
    /// the model is, and nothing elsewhere.
    pub fn bare(&self) -> &Raster {
        &self.all
    }

    fn index(&self, x: i32, y: i32) -> usize {
        (y - self.area.y0) as usize * self.area.w() as usize + (x - self.area.x0) as usize
    }

    /// Puts into `to` what the model looks like in `r` with the colors `work` on it. What is see-through
    /// there shows what it came with.
    pub fn show(&self, work: &Raster, to: &mut Raster, r: Rect) {
        to.edit_held(r.and(self.area), |x, y, row| {
            let n = row.len();
            let (mut new, mut old) = ([[0; 4]; TILE], [[0; 4]; TILE]);
            work.read_row(x, y, &mut new[..n]);
            self.all.read_row(x, y, &mut old[..n]);
            self.of.px().read_row(x, y, row);
            let from = self.index(x, y);
            for (i, o) in row.iter_mut().enumerate() {
                let own = self.own[from + i];
                if new[i] != old[i] && own[3] > 0 {
                    let c = self.seen[from + i].lit(over(own, new[i]));
                    *o = [c[0], c[1], c[2], own[3]];
                }
            }
        });
    }

    /// Where the points of the model are, from the corner of `area`.
    fn places(&self) -> Vec<P3> {
        let a = self.area;
        self.of.places(pt(a.x0 as f64, a.y0 as f64), (a.w() as u32, a.h() as u32))
    }

    fn sight<'a>(&'a self, at: &'a [P3]) -> Sight<'a> {
        let p = &self.of.pose;
        Sight { solid: &self.of.solid, at, seen: &self.seen, size: (self.area.w() as usize, self.area.h() as usize), perspective: p.looks.perspective, step: 1.0 / p.size as f32 }
    }

    /// The model with the colors `work` on what is seen of it. `None` if that changes nothing.
    pub fn painted(&self, work: &Raster) -> Option<Front> {
        let r = work.changed_from(&self.all).and(self.area);
        if r.is_empty() {
            return None;
        }
        let wide = r.w() as usize;
        let mut new: Vec<Option<Px>> = vec![None; wide * r.h() as usize];
        new.par_chunks_mut(wide).enumerate().for_each(|(i, row)| {
            let y = r.y0 + i as i32;
            let (mut a, mut b) = (vec![[0; 4]; wide], vec![[0; 4]; wide]);
            work.read_row(r.x0, y, &mut a);
            self.all.read_row(r.x0, y, &mut b);
            let from = self.index(r.x0, y);
            for (j, o) in row.iter_mut().enumerate() {
                *o = (a[j] != b[j] && self.own[from + j][3] > 0).then_some(if a[j][3] == 0 { [0; 4] } else { a[j] });
            }
        });
        if new.par_iter().all(|n| n.is_none()) {
            return None;
        }
        let f = &self.of;
        let step = Paint::step(f.radius(), f.pose.size);
        let mut paint = match &f.paint {
            Some(p) => Paint::clone(p).fine_enough(&f.solid, step),
            None => Paint::new(&f.solid, step),
        };
        let at = self.places();
        let local = Rect::new(r.x0 - self.area.x0, r.y0 - self.area.y0, r.x1 - self.area.x0, r.y1 - self.area.y0);
        self.sight(&at).lay(&mut paint, f.faces(), local, &new);
        let mut all = self.all.clone();
        all.edit_held(r, |x, y, row| {
            let (to, from) = ((y - r.y0) as usize * wide + (x - r.x0) as usize, self.index(x, y));
            for (i, o) in row.iter_mut().enumerate() {
                if let Some(c) = new[to + i] {
                    *o = if c[3] == 255 { c } else { solid(over(self.own[from + i], c)) };
                }
            }
        });
        Some(self.with(paint, all, r))
    }

    /// The model with other paint on it that didn't come from here.
    pub(super) fn repainted(&self, paint: Paint) -> Front {
        let (at, a) = (self.places(), self.area);
        let mut all = self.all.clone();
        let sight = self.sight(&at);
        all.edit_held(a, |x, y, row| {
            let from = self.index(x, y);
            for (i, o) in row.iter_mut().enumerate() {
                let own = self.own[from + i];
                if let Some(f) = self.seen[from + i].on().filter(|_| own[3] > 0) {
                    let t = sight.weights(f, (x - a.x0) as f32 + i as f32 + 0.5, (y - a.y0) as f32 + 0.5);
                    let c = paint.at(f, t).0;
                    *o = solid(std::array::from_fn(|k| bright(own[k]) * (1.0 - c[3]) + c[k]));
                }
            }
        });
        self.with(paint, all, a)
    }

    fn with(&self, paint: Paint, all: Raster, r: Rect) -> Front {
        let mut px = self.of.px().clone();
        self.show(&all, &mut px, r);
        Front { of: Arc::new(self.of.wearing((!paint.is_empty()).then(|| Arc::new(paint)), px)), all, ..self.clone() }
    }

    /// The triangle that is seen at a place in the picture, and where on it.
    pub(super) fn at(&self, x: i32, y: i32) -> Option<(usize, [f32; 3])> {
        let a = self.area;
        let f = if a.contains(x, y) { self.seen[self.index(x, y)].on()? } else { return None };
        let at = self.places();
        Some((f, self.sight(&at).weights(f, (x - a.x0) as f32 + 0.5, (y - a.y0) as f32 + 0.5)))
    }
}
