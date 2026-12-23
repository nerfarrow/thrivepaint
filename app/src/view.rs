//! One open picture as the window sees it: its file, where on it the view is, and its pixels
//! as blocks the graphics card can draw.

use crate::icons::texture;
use gtk::gdk;
use std::{cell::Cell, cell::RefCell, collections::HashMap, path::PathBuf, sync::Arc};

thread_local! {
    /// A picture bigger than the window can be scrolled until its edge is in the middle (Settings).
    pub static OVERSCROLL: Cell<bool> = const { Cell::new(true) };
}

pub fn overscroll() -> bool {
    OVERSCROLL.get()
}
use thrivepaint_core::{Px, color, document::Document, editor::Editor, files::{Kind, Options}, geom::{pt, Pt, Rect}, model};

pub const STEPS: [f64; 26] = [
    0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.08, 0.12, 0.16, 0.25, 0.33, 0.5, 0.66, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 64.0,
];

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub zoom: f64,
    /// The place in the picture at the middle of the window.
    pub centre: Pt,
    /// Keeps fitting the window as that changes size.
    pub fit: bool,
    /// What it was before it was fitted, to go back to.
    pub before: Option<(f64, Pt)>,
}

impl View {
    /// Where the picture's top left is in the window: whole pixels, so that nothing blurs.
    pub fn origin(&self, size: (f64, f64)) -> Pt {
        pt((size.0 / 2.0 - self.centre.x * self.zoom).round(), (size.1 / 2.0 - self.centre.y * self.zoom).round())
    }

    pub fn to_picture(&self, size: (f64, f64), p: Pt) -> Pt {
        let o = self.origin(size);
        pt((p.x - o.x) / self.zoom, (p.y - o.y) / self.zoom)
    }

    /// The part of the picture the window shows.
    pub fn shows(&self, size: (f64, f64)) -> Rect {
        Rect::around([self.to_picture(size, pt(0.0, 0.0)), self.to_picture(size, pt(size.0, size.1))].into_iter())
    }

    /// Changes the zoom with the place under `at` staying where it is.
    pub fn zoom_at(&mut self, size: (f64, f64), at: Pt, zoom: f64, doc: (f64, f64)) {
        let p = self.to_picture(size, at);
        self.zoom = zoom.clamp(STEPS[0], STEPS[STEPS.len() - 1]);
        self.centre = pt(p.x - (at.x - size.0 / 2.0) / self.zoom, p.y - (at.y - size.1 / 2.0) / self.zoom);
        self.fit = false;
        self.settle(size, doc);
    }

    /// The same for the 3D view, where the picture isn't seen: what is under `at` stays there,
    /// as long as the window's middle is on the picture.
    pub fn zoom_toward(&mut self, size: (f64, f64), at: Pt, zoom: f64, doc: (f64, f64)) {
        let p = self.to_picture(size, at);
        self.zoom = zoom.clamp(STEPS[0], STEPS[STEPS.len() - 1]);
        let c = pt(p.x - (at.x - size.0 / 2.0) / self.zoom, p.y - (at.y - size.1 / 2.0) / self.zoom);
        self.centre = pt(c.x.clamp(0.0, doc.0), c.y.clamp(0.0, doc.1));
        self.fit = false;
    }

    /// A picture that fits is in the middle; a bigger one can go no further than its edge at the middle.
    pub fn settle(&mut self, size: (f64, f64), doc: (f64, f64)) {
        let one = |c: f64, view: f64, all: f64| if all * self.zoom <= view { all / 2.0 } else { c.clamp(0.0, all) };
        self.centre = pt(one(self.centre.x, size.0, doc.0), one(self.centre.y, size.1, doc.1));
    }

    /// No scrolling past the edge: a picture bigger than the window goes no further than its edge at
    /// the window's, and one that fits is in the middle.
    pub fn keep_in(&mut self, size: (f64, f64), doc: (f64, f64)) {
        let one = |c: f64, view: f64, all: f64| {
            let half = view / 2.0 / self.zoom;
            if all * self.zoom <= view { all / 2.0 } else { c.clamp(half, all - half) }
        };
        self.centre = pt(one(self.centre.x, size.0, doc.0), one(self.centre.y, size.1, doc.1));
    }

    pub fn pan(&mut self, dx: f64, dy: f64, doc: (f64, f64)) {
        let c = self.centre + pt(dx / self.zoom, dy / self.zoom);
        self.centre = pt(c.x.clamp(0.0, doc.0), c.y.clamp(0.0, doc.1));
        self.fit = false;
    }

    pub fn fit_to(&mut self, size: (f64, f64), doc: (f64, f64), only_shrink: bool) {
        let room = |v: f64| (v - 24.0).max(8.0);
        let z = (room(size.0) / doc.0).min(room(size.1) / doc.1);
        self.zoom = if only_shrink { z.min(1.0) } else { z }.clamp(STEPS[0], STEPS[STEPS.len() - 1]);
        self.centre = pt(doc.0 / 2.0, doc.1 / 2.0);
    }

    /// The same once more, for a window or a picture of another size. One that was made bigger to
    /// fill the window stays that way.
    pub fn fit_again(&mut self, size: (f64, f64), doc: (f64, f64)) {
        self.fit_to(size, doc, self.zoom <= 1.0);
    }

    pub fn next(&self, up: bool) -> f64 {
        let z = self.zoom;
        if up {
            STEPS.iter().copied().find(|s| *s > z * 1.001).unwrap_or(64.0)
        } else {
            STEPS.iter().rev().copied().find(|s| *s < z * 0.999).unwrap_or(0.01)
        }
    }
}

const BLOCK: i32 = 256;

/// The picture as it looks, in squares of that many pixels. Seen from far off each of them stands
/// for several of the picture's (`k` by `k`), so that the screen never gets much more than it shows.
#[derive(Default)]
pub struct Blocks {
    /// By `k` and place.
    have: HashMap<(i32, i32, i32), Block>,
    size: (u32, u32),
    /// The picture's notes these were drawn for, and from its colour profile into the screen's (sRGB).
    notes: Option<Arc<Vec<(String, String)>>>,
    shown: Option<Arc<color::Convert>>,
}

struct Block {
    px: Vec<Px>,
    drawn: Option<gdk::Texture>,
    /// The part of the picture that changed since.
    stale: Rect,
}

impl Blocks {
    /// Brings every square that `shows` touches up to date and hands them out. `zoom` is in the
    /// screen's own pixels. A square at the edge can stick out of the picture.
    /// `dirty` is what changed since the last time.
    pub fn look(&mut self, doc: &Document, dirty: Rect, shows: Rect, zoom: f64) -> Vec<(Rect, gdk::Texture)> {
        if self.size != (doc.w, doc.h) {
            *self = Blocks { have: HashMap::new(), size: (doc.w, doc.h), ..Blocks::default() };
        }
        if !self.notes.as_ref().is_some_and(|n| Arc::ptr_eq(n, &doc.notes)) {
            let shown = color::Convert::new(doc.profile().as_deref(), None).map(Arc::new);
            if shown.is_some() || self.shown.is_some() {
                self.have.values_mut().for_each(|b| b.drawn = None);
            }
            (self.notes, self.shown) = (Some(doc.notes.clone()), shown);
        }
        let rect = |(k, x, y): (i32, i32, i32)| Rect::new(x * BLOCK * k, y * BLOCK * k, (x + 1) * BLOCK * k, (y + 1) * BLOCK * k).and(doc.bounds());
        if !dirty.is_empty() {
            self.have.iter_mut().for_each(|(key, b)| b.stale = b.stale.or(rect(*key).and(dirty)));
        }
        let see = shows.and(doc.bounds());
        if see.is_empty() {
            return vec![];
        }
        let k = (0..8).map(|n| 1 << n).take_while(|k| *k as f64 * zoom <= 1.0).last().unwrap_or(1);
        let side = BLOCK * k;
        let all: Vec<_> = (see.y0 / side..=(see.y1 - 1) / side).flat_map(|y| (see.x0 / side..=(see.x1 - 1) / side).map(move |x| (k, x, y))).collect();
        let up = |v: i32| v.div_euclid(k) + (v % k != 0) as i32;
        let part = |key, s: Rect| Rect::new(s.x0 / k * k, s.y0 / k * k, up(s.x1) * k, up(s.y1) * k).and(rect(key));
        // Those out of sight stay for a while: one looks back and forth.
        if self.have.len() > 2 * all.len() + 64 {
            self.have.retain(|key, _| all.contains(key));
        }
        let stale: Vec<_> = all.iter().map(|key| (*key, self.have.get(key).map_or(rect(*key), |b| b.stale))).filter(|(_, s)| !s.is_empty()).map(|(key, s)| (key, part(key, s))).collect();
        let new = doc.compose_small(&stale.iter().map(|(_, part)| *part).collect::<Vec<_>>(), k as usize);
        for ((key, part), new) in stale.into_iter().zip(new) {
            let r = rect(key);
            let (w, wide) = (up(r.w()) as usize, up(part.w()) as usize);
            let b = self.have.entry(key).or_insert_with(|| Block { px: vec![[0; 4]; w * up(r.h()) as usize], drawn: None, stale: r });
            let to = b.px.chunks_mut(w).skip(((part.y0 - r.y0) / k) as usize);
            for (to, from) in to.zip(new.chunks(wide)) {
                to[((part.x0 - r.x0) / k) as usize..][..wide].copy_from_slice(from);
            }
            (b.stale, b.drawn) = (Rect::EMPTY, None);
        }
        all.iter()
            .map(|key| {
                let (r, b) = (rect(*key), self.have.get_mut(key).expect("just made"));
                let (w, h) = (up(r.w()), up(r.h()));
                let shown = &self.shown;
                let t = b
                    .drawn
                    .get_or_insert_with(|| match shown {
                        Some(c) => {
                            let mut px = b.px.clone();
                            c.run(&mut px);
                            texture(w as u32, h as u32, &px)
                        }
                        None => texture(w as u32, h as u32, &b.px),
                    })
                    .clone();
                (Rect::new(r.x0, r.y0, r.x0 + w * k, r.y0 + h * k), t)
            })
            .collect()
    }
}

/// One open picture.
pub struct Pic {
    pub ed: RefCell<Editor>,
    pub path: RefCell<Option<PathBuf>>,
    pub kind: Cell<Option<Kind>>,
    /// Its file is a 3D model: of which kind, and how it was saved.
    pub solid: Cell<Option<(model::Kind, model::Keep)>>,
    /// What it is called as long as it has no file of its own: after the 3D model it shows.
    pub title: Option<String>,
    /// That a file can't keep a 3D model has been said.
    pub told: Cell<bool>,
    /// How it was last saved; asked once for every picture.
    pub options: Cell<Option<(Kind, Options)>>,
    /// How many pictures there are in its file, of which this is the first.
    pub pages: Cell<u32>,
    pub view: Cell<View>,
    /// Where the picture's top left was when it was last shown (`Document::at`).
    pub at: Cell<(i32, i32)>,
    /// Not shown yet: the first time decides the zoom.
    pub fresh: Cell<bool>,
    pub blocks: RefCell<Blocks>,
    /// Its 3D models drawn for the window.
    pub shots: RefCell<crate::sight::Shots>,
    pub small: RefCell<Option<gdk::Texture>>,
    pub small_of: Cell<u64>,
}

impl Pic {
    pub fn new(ed: Editor, path: Option<PathBuf>, kind: Option<Kind>) -> Pic {
        let at = Cell::new(ed.doc.at);
        Pic {
            at,
            ed: RefCell::new(ed),
            path: RefCell::new(path),
            kind: Cell::new(kind),
            solid: Cell::new(None),
            title: None,
            told: Cell::new(false),
            options: Cell::new(None),
            pages: Cell::new(1),
            view: Cell::new(View { zoom: 1.0, centre: pt(0.0, 0.0), fit: false, before: None }),
            fresh: Cell::new(true),
            blocks: RefCell::default(),
            shots: RefCell::default(),
            small: RefCell::default(),
            small_of: Cell::new(0),
        }
    }

    pub fn name(&self) -> String {
        match &*self.path.borrow() {
            Some(p) => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            None => self.title.clone().unwrap_or("Untitled".into()),
        }
    }

    /// Nothing is lost when it is closed. A file that has a 3D model is as good when that was only turned.
    pub fn is_saved(&self) -> bool {
        let e = self.ed.borrow();
        let of_model = self.kind.get().is_none() && (self.solid.get().is_some() || self.title.is_some());
        // What is still being worked out isn't in the history yet.
        e.working().is_none() && (e.is_saved() || of_model && e.only_model() && e.only_turned())
    }

    /// New and nothing done to it.
    pub fn untouched(&self) -> bool {
        let e = self.ed.borrow();
        self.path.borrow().is_none() && self.title.is_none() && e.history.steps().len() == 1 && e.is_saved()
    }

    pub fn size(&self) -> (f64, f64) {
        let e = self.ed.borrow();
        (e.doc.w as f64, e.doc.h as f64)
    }
}
