//! Working on 3D models with a brush: it goes over the model like any other brush over a picture, and every
//! stroke is a step.

use super::*;
use crate::model::{sculpt::Kind, Sculptor};

impl Editor {
    /// A stroke goes over a model at the moment.
    pub fn sculpting(&self) -> bool {
        matches!(self.live, Live::Sculpt(_))
    }

    pub(super) fn press_sculpt(&mut self, o: &Options, p: Pt, b: Button, m: Mods) {
        self.open = None;
        // Going by what is drawn, the one that is there is the one that is meant.
        if self.doc.layer().figure().is_none_or(|f| !f.up_to_date()) {
            self.sharpen();
        }
        self.go_under(p);
        if self.doc.layer().figure().is_none() {
            return;
        }
        if !carving::shows_at(self.doc.layer(), p) {
            return self.lend(p, b == Button::Right);
        }
        if self.doc.layer().figure().is_some_and(|f| !f.up_to_date()) {
            self.sharpen();
        }
        let Some(f) = self.doc.layer().figure().cloned() else { return };
        let mut set = o.sculpt;
        if b == Button::Right {
            set.kind = set.kind.other();
        }
        if m.shift {
            set.kind = Kind::Smooth;
        }
        let front = if set.kind == Kind::Simplify { self.front() } else { None };
        if let Some(s) = Sculptor::new(f, front, p, &set, self.doc.selection.clone()) {
            self.live = Live::Sculpt(Box::new(s));
        }
    }

    /// The model is drawn as it is under the hand by now.
    pub(super) fn mold(&mut self) {
        if let Live::Sculpt(s) = &mut self.live {
            let r = s.look();
            if !r.is_empty() {
                let l = Arc::make_mut(&mut self.doc.layers[self.doc.active]);
                // It may have been drawn more finely since the brush went down.
                let also = if l.figure().is_some() { l.px.changed_from(s.px()) } else { Rect::EMPTY };
                l.px = s.px().clone();
                self.dirty = self.dirty.or(r).or(also);
            }
        }
    }

    /// The brush is lifted.
    pub(super) fn sculpted(&mut self, s: Sculptor) {
        let (name, layer) = (s.kind().step(), self.doc.active);
        match s.end() {
            Some(f) => {
                self.dirty = self.dirty.or(stand(&mut self.doc, layer, &f));
                self.step(name);
            }
            // Nothing came of it: then it is the model it was.
            None => {
                let was = self.history.now().doc.layers.get(layer).cloned();
                if let Some(l) = was.filter(|l| l.model.is_some()) {
                    self.dirty = self.dirty.or(l.px.changed_from(&self.doc.layers[layer].px));
                    self.doc.layers[layer] = l;
                }
            }
        }
        self.stamp += 1;
    }
}
