//! Changing the shape of 3D models: shapes put on them and cuts through them that stay open like
//! everything else that was drawn last, and what the menu does. All of it goes on beside the window; the
//! step is made once it is done. Whatever else is done with the picture before waits for that.

use super::*;
use crate::model::shape::{by_outline, Body, Carve, Job, Op, What, Work};
use std::time::Duration;

/// A model is to be seen there.
pub(super) fn shows_at(l: &Layer, p: Pt) -> bool {
    l.visible && l.figure().is_some() && l.px.get(p.x.floor() as i32, p.y.floor() as i32)[3] > 0
}

/// What the next one of these may be part of.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    Tune,
    Nudge,
}

pub(super) struct Pending {
    /// Not while it is being pulled at once more: what comes of it is out of date then.
    job: Option<Job>,
    layer: usize,
    name: &'static str,
    join: bool,
    then: Then,
}

impl Editor {
    /// How long the shape of a model is being worked on already, if it is.
    pub fn working(&self) -> Option<Duration> {
        Some(self.pending.as_ref()?.job.as_ref()?.begun.elapsed())
    }

    /// Takes what is done by now. Says whether there was something.
    pub fn collect(&mut self) -> bool {
        if self.busy() || !self.pending.as_mut().and_then(|p| p.job.as_mut()).is_some_and(|j| j.done()) {
            return false;
        }
        self.finish();
        true
    }

    /// What there is to say about the last one.
    pub fn said(&mut self) -> Option<String> {
        self.said.take()
    }

    /// Nobody waits for it any more. Everything is as at the last step.
    pub fn call_off(&mut self, tool: Tool) -> bool {
        let any = self.pending.take().is_some();
        if any {
            self.go_to(self.history.at(), tool);
        }
        any
    }

    /// Waits for it.
    pub(super) fn finish(&mut self) {
        let Some(mut p) = self.pending.take() else { return };
        let Some(job) = p.job.take() else { return };
        match job.end() {
            Ok(done) => {
                let f = done.figure;
                if let Some(Open { item: Item::Model(now), layer, .. }) = &mut self.open {
                    if *layer == p.layer {
                        *now = f.clone();
                    }
                }
                self.dirty = self.dirty.or(stand(&mut self.doc, p.layer, &f));
                self.step_or_join(p.name, p.join);
                (self.tuning, self.nudging) = (p.then == Then::Tune, p.then == Then::Nudge);
                self.said = done.words;
            }
            Err(e) => self.said = Some(e),
        }
        self.stamp += 1;
    }

    /// The one that is open as it is now, afresh from the model without it.
    fn carve(&mut self, name: &'static str, join: bool, then: Then) {
        let Some(Open { item: Item::Carve(c), layer, o, .. }) = &self.open else { return };
        let (work, layer) = (Work { op: c.op(o.primary), to: c.base.clone() }, *layer);
        // One that wasn't done yet has made no step that this could be part of: this one is that step.
        let (name, join) = self.pending.take().map_or((name, join), |p| (p.name, p.join));
        self.pending = Some(Pending { job: Some(Job::start(work, (self.doc.w, self.doc.h))), layer, name, join, then });
        self.stamp += 1;
    }

    /// Changes the shape of the model on the layer being worked on. Says whether there is one.
    pub fn reshape(&mut self, name: &'static str, op: Op) -> bool {
        let held = self.figure().is_some();
        self.settle();
        let Some(f) = self.doc.layer().figure().cloned() else { return false };
        if held {
            self.pick_up();
        }
        let job = Job::start(Work { op, to: f }, (self.doc.w, self.doc.h));
        self.pending = Some(Pending { job: Some(job), layer: self.doc.active, name, join: false, then: Then::Nothing });
        self.stamp += 1;
        true
    }

    /// Other settings for the one that is open.
    pub(super) fn tune_carve(&mut self, to: &Options) -> bool {
        let Some(Open { item: Item::Carve(c), o, .. }) = &mut self.open else { return false };
        let changed = c.tune(&to.carve) || to.carve.primary && to.primary != o.primary;
        *o = to.clone();
        o.carve = c.set.clone();
        if changed {
            let name = self.open.as_ref().expect("just seen").item.step(None);
            self.carve(name, self.tuning, Then::Tune);
        }
        changed
    }

    pub(super) fn nudge_carve(&mut self, by: Pt, joins: bool) {
        self.look_at_base();
        let Some(x) = &mut self.open else { return };
        x.item = x.item.moved(by);
        if let Item::Carve(c) = &x.item {
            x.o.carve = c.set.clone();
        }
        let name = x.item.step(Some(Hold::Move));
        self.carve(name, joins, Then::Nudge);
    }

    /// A place on the surface is found in the picture of the model without what is open.
    fn look_at_base(&mut self) {
        let Some(Open { item: Item::Carve(c), .. }) = &self.open else { return };
        if c.front.is_none() {
            let front = self.front_of(&c.base.clone());
            if let Some(Open { item: Item::Carve(c), .. }) = &mut self.open {
                c.front = Some(front);
            }
        }
    }

    /// Goes to the layer whose model is there, if it isn't that of the one being worked on.
    pub(super) fn go_under(&mut self, p: Pt) {
        if !shows_at(self.doc.layer(), p) {
            if let Some(i) = self.doc.layers.iter().rposition(|l| shows_at(l, p)) {
                self.set_active(i);
            }
        }
    }

    /// Turns the model at that place so that it stands on the face that is there. Says whether there is one.
    pub fn lay_flat(&mut self, p: Pt) -> bool {
        self.sharpen();
        self.go_under(p);
        let Some(m) = self.front().and_then(|f| f.laid(p)) else { return false };
        self.reshape("Lay 3D Model Flat", Op::Move(m))
    }

    /// What is being worked on is pulled at once more: nobody needs to wait for what it was before.
    pub(super) fn take_again(&mut self, tool: Tool, p: Pt, b: Button, reach: f64) -> bool {
        let Some(x) = self.open.as_ref().filter(|x| x.item.tool() == tool && matches!(x.item, Item::Carve(_))) else { return false };
        if self.pending.is_none() || x.hold(p, b, reach).is_none() {
            return false;
        }
        self.pending.as_mut().expect("just seen").job = None;
        true
    }

    /// The model is turned from beside it, as if its own tool were at hand.
    pub(super) fn lend(&mut self, p: Pt, right: bool) {
        self.open = None;
        self.pick_up();
        if let Some(x) = &self.open {
            let hold = if right { Hold::Turn } else { Hold::Spin };
            self.lent = true;
            self.live = Live::Hold { hold, start: p, from: x.item.clone(), fresh: false, dragged: false };
        }
    }

    /// The button goes down with one of the two tools.
    pub(super) fn press_carve(&mut self, tool: Tool, o: &Options, p: Pt, b: Button, m: Mods, reach: f64) {
        let right = b == Button::Right;
        if let Some(x) = self.open.as_ref().filter(|x| x.item.tool() == tool) {
            if let Some(hold) = x.hold(p, b, reach) {
                self.look_at_base();
                let from = self.open.as_ref().expect("it is there").item.clone();
                self.live = Live::Hold { hold, start: p, from, fresh: false, dragged: false };
                return;
            }
        }
        // What is under the pointer is seen by what is drawn.
        self.sharpen();
        let on = |l: &Layer| shows_at(l, p);
        self.go_under(p);
        if self.doc.layer().figure().is_none() {
            return self.open = None;
        }
        // Beside it, except for a line that begins there.
        if !on(self.doc.layer()) && (tool == Tool::Solid || right || o.carve.plane != crate::model::shape::Plane::Drawn) {
            let Some(x) = self.open.as_ref().filter(|x| x.item.tool() == tool) else { return self.lend(p, right) };
            self.live = Live::Hold { hold: Hold::Spin, start: p, from: x.item.clone(), fresh: false, dragged: false };
            return;
        }
        self.open = None;
        let Some(front) = self.front() else { return };
        let c = if tool == Tool::Solid { Carve::shape(front, p, &o.carve, reach, m.shift) } else { Carve::cut(front, p, &o.carve, reach) };
        let Some(c) = c else { return };
        let item = Item::Carve(Box::new(c));
        self.begin(item.clone(), o);
        self.adopt();
        self.live = Live::Hold { hold: Hold::New, start: p, from: item, fresh: true, dragged: false };
        self.stamp += 1;
    }

    /// The settings are what it has become under the hand.
    fn adopt(&mut self) {
        if let Some(Open { item: Item::Carve(c), o, on, spread, .. }) = &mut self.open {
            o.carve = c.set.clone();
            (*on, *spread) = (None, None);
        }
    }

    /// It was pulled at. Says whether it was one of these.
    pub(super) fn carve_follows(&mut self, hold: Hold) -> bool {
        let Some(Open { item: Item::Carve(c), layer, .. }) = &self.open else { return false };
        let (base, layer) = (c.base.clone(), *layer);
        if hold == Hold::Spin {
            // The model with it is looked at from there as well.
            if let Some(f) = self.doc.layers[layer].figure() {
                let mut f = Figure::clone(f);
                f.stand_like(&base);
                self.dirty = self.dirty.or(stand(&mut self.doc, layer, &f));
            }
        }
        self.adopt();
        self.stamp += 1;
        true
    }

    /// The button went up again. Says whether it was one of these.
    pub(super) fn let_carve_go(&mut self, hold: Hold, fresh: bool, dragged: bool) -> bool {
        if std::mem::take(&mut self.lent) {
            if dragged {
                self.step(if hold == Hold::Turn { "Roll 3D Model" } else { "Turn 3D Model" });
            }
            self.open = None;
            return true;
        }
        let Some(x) = &self.open else { return false };
        let Item::Carve(c) = &x.item else { return false };
        let name = if fresh { x.item.tool().label() } else { x.item.step(Some(hold)) };
        let nothing = fresh && !dragged && matches!(c.what, What::Cut { line: Some(_), .. });
        if hold == Hold::Spin && dragged {
            self.step(name);
        } else if hold == Hold::Spin || nothing {
            // A click beside it is the end of it.
            self.open = None;
        } else if fresh || dragged || self.pending.is_some() {
            self.carve(name, false, Then::Nothing);
        }
        self.stamp += 1;
        true
    }

    /// What is drawn on the layer becomes a model on a layer of its own, and that one isn't seen any more.
    /// With something selected only what of it is.
    pub fn solid_from_layer(&mut self, looks: Looks) -> Result<(), String> {
        self.settle();
        let i = self.doc.active;
        if self.doc.layer().figure().is_some() {
            return Err("This layer is a 3D model already. Choose the layer with the drawing or the text in the Layers window.".into());
        }
        let mut px = self.doc.layer().px.clone();
        if let Some(s) = &self.doc.selection {
            let mask = s.mask();
            px.edit_held(px.bounds(), |x, y, row| (x..).zip(row).filter(|(x, _)| mask.get(*x, y) < 128).for_each(|(_, p)| *p = [0; 4]));
        }
        let solid = by_outline(&px, &Stop::default())?;
        let mut f = Figure::new(Arc::new(solid), (self.doc.w, self.doc.h), looks);
        f.show_so((self.doc.w, self.doc.h), |f| f.look_from(-20.0, 50.0, 0.0));
        let name = format!("{} in 3D", self.doc.layers[i].name);
        Arc::make_mut(&mut self.doc.layers[i]).visible = false;
        self.doc.layers.insert(i + 1, Arc::new(Layer::of_model(name, f)));
        self.doc.active = i + 1;
        self.all_dirty("3D Model From Layer");
        self.pick_up();
        Ok(())
    }

    /// The models on other layers, to put one of them on this one: their layers and names.
    pub fn others(&self) -> Vec<(usize, String)> {
        let there = |i: usize| i != self.doc.active && self.doc.layers[i].figure().is_some();
        (0..self.doc.layers.len()).rev().filter(|i| there(*i)).map(|i| (i, self.doc.layers[i].name.clone())).collect()
    }

    pub fn body(&self, layer: usize) -> Result<Body, String> {
        let l = self.doc.layers.get(layer).ok_or("That layer is gone.")?;
        Body::of(l.name.clone(), l.figure().ok_or("That layer isn't a 3D model any more.")?)
    }
}
