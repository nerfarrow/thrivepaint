//! Every step ever taken, each with the picture as it was after it. Going back is picking another one.

use crate::document::{Document, Layer};
use crate::open::Open;
use crate::transform::Floating;
use std::{collections::HashSet, sync::Arc};

#[derive(Clone)]
pub struct Step {
    pub name: &'static str,
    pub doc: Document,
    /// Pixels being moved at that point, so that going back to it lets you go on moving them.
    pub floating: Option<Floating>,
    /// The same for a shape, a line, a text and so on that could still be changed.
    pub open: Option<Open>,
    /// Tells steps apart after others were thrown away; used to know whether a file is saved.
    pub id: u64,
    /// Memory that only came in with this step.
    bytes: usize,
}

pub struct History {
    steps: Vec<Step>,
    at: usize,
    next_id: u64,
    pub limit: usize,
}

impl History {
    pub fn new(name: &'static str, doc: Document) -> History {
        let bytes = own_bytes(&doc, None, None, None);
        History { steps: vec![Step { name, doc, floating: None, open: None, id: 0, bytes }], at: 0, next_id: 1, limit: 2 << 30 }
    }

    /// Steps that were undone are gone once something new is done.
    pub fn push(&mut self, name: &'static str, doc: Document, floating: Option<Floating>, open: Option<Open>) {
        self.steps.truncate(self.at + 1);
        let bytes = own_bytes(&doc, floating.as_ref(), open.as_ref(), Some(&self.steps[self.at]));
        self.steps.push(Step { name, doc, floating, open, id: self.next_id, bytes });
        self.next_id += 1;
        // Out of room: the oldest steps go, never the last twenty.
        while self.steps.len() > 20 && self.bytes() > self.limit {
            self.steps.remove(0);
        }
        self.at = self.steps.len() - 1;
    }

    /// Changes the step just made instead of adding one (dragging a slider, say).
    pub fn amend(&mut self, doc: Document, floating: Option<Floating>, open: Option<Open>) {
        let before = self.at.checked_sub(1).map(|i| &self.steps[i]);
        let bytes = own_bytes(&doc, floating.as_ref(), open.as_ref(), before);
        let s = &mut self.steps[self.at];
        (s.doc, s.floating, s.open, s.bytes) = (doc, floating, open, bytes);
        // It isn't the picture that was saved any more.
        s.id = self.next_id;
        self.next_id += 1;
    }

    /// For what is the same picture, only drawn better: it stays the same step, also for a file it was saved in.
    pub fn each_layer_now(&mut self, mut f: impl FnMut(usize, &mut Arc<Layer>)) {
        let mut s = self.steps[self.at].clone();
        s.doc.layers.iter_mut().enumerate().for_each(|(i, l)| f(i, l));
        let before = self.at.checked_sub(1).map(|i| &self.steps[i]);
        s.bytes = own_bytes(&s.doc, s.floating.as_ref(), s.open.as_ref(), before);
        self.steps[self.at] = s;
    }

    /// Calls the step just made something else.
    pub fn rename(&mut self, name: &'static str) {
        self.steps[self.at].name = name;
    }

    pub fn bytes(&self) -> usize {
        self.steps.iter().map(|s| s.bytes).sum()
    }
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
    pub fn at(&self) -> usize {
        self.at
    }
    pub fn now(&self) -> &Step {
        &self.steps[self.at]
    }
    pub fn can_undo(&self) -> bool {
        self.at > 0
    }
    pub fn can_redo(&self) -> bool {
        self.at + 1 < self.steps.len()
    }
    pub fn go(&mut self, to: usize) -> &Step {
        self.at = to.min(self.steps.len() - 1);
        self.now()
    }
}

fn own_bytes(doc: &Document, floating: Option<&Floating>, open: Option<&Open>, before: Option<&Step>) -> usize {
    /// Where each piece is, and how large.
    fn all<'a>(doc: &'a Document, f: Option<&'a Floating>, o: Option<&'a Open>) -> impl Iterator<Item = (usize, usize)> + 'a {
        let loose = f.into_iter().flat_map(|f| f.tile_ptrs()).chain(o.into_iter().flat_map(|o| o.tile_ptrs()));
        let tiles = doc.layers.iter().flat_map(|l| l.px.tile_ptrs()).chain(loose);
        tiles.map(|p| (p, size_of::<crate::raster::Tile>())).chain(doc.layers.iter().filter_map(|l| l.model.as_deref()).chain(o.and_then(|o| o.beneath())).flat_map(|m| m.ptrs()))
    }
    let old: HashSet<(usize, usize)> = before.map(|b| all(&b.doc, b.floating.as_ref(), b.open.as_ref()).collect()).unwrap_or_default();
    let new: HashSet<(usize, usize)> = all(doc, floating, open).filter(|p| !old.contains(p)).collect();
    new.iter().map(|p| p.1).sum()
}
