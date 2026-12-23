//! The brush that changes the shape of 3D models: its row, and how it shows on the canvas.

use crate::{app::App, bars::*, carving, options::{self, icon_rows, number, percent, row}};
use gtk::prelude::*;
use std::{cell::Cell, rc::Rc};
use thrivepaint_core::{
    editor::{Options, Tool},
    model::{sculpt::{usual, Kind}, shape::Op},
};

pub struct Bar {
    pub width: gtk::SpinButton,
    within: gtk::SpinButton,
    /// It is being put right, not used.
    setting: Cell<bool>,
}

fn mine(t: Tool, _: &Options) -> bool {
    t == Tool::Sculpt
}

fn fewer(t: Tool, o: &Options) -> bool {
    t == Tool::Sculpt && o.sculpt.kind == Kind::Simplify
}

pub fn wire(app: &Rc<App>) {
    let tb = options::toolbar(app);
    let b = &app.bars;
    let kinds = [
        ("sculpt-pull", "Pull the surface out (right button: push it in)", Kind::Pull),
        ("sculpt-push", "Push the surface in (right button: pull it out)", Kind::Push),
        ("sculpt-grab", "Take hold of a place and drag it along", Kind::Grab),
        ("sculpt-smooth", "Smooth it; Shift does that with the others too", Kind::Smooth),
        ("sculpt-simplify", "Fewer triangles where they make no difference", Kind::Simplify),
    ];
    b.add(&row(&tb, icon_rows(&kinds), |o| o.sculpt.kind, |o, v| o.sculpt.kind = v), mine);
    let width = fine(1.0, 2000.0, 100.0, "How wide the brush is, in pixels; [ and ] change it");
    number(&tb, &width, |o| o.sculpt.width, |o, v| o.sculpt.width = v);
    b.add(&line(&[label("Width").upcast_ref(), width.upcast_ref()]), mine);
    b.add(&percent(&tb, "Strength", "How much it does at once", |o| o.sculpt.strength, |o, v| o.sculpt.strength = v), |t, o| mine(t, o) && !matches!(o.sculpt.kind, Kind::Grab | Kind::Simplify));

    let within = fine(0.01, 1000.0, 0.01, "How far the surface may be from where it was, in mm. The more, the fewer triangles.");
    within.set_width_chars(5);
    let a = app.clone();
    within.connect_value_changed(move |s| {
        if !a.sculpting.get().is_some_and(|b| b.setting.get()) {
            a.set(|o| o.sculpt.within = Some(s.value()));
        }
    });
    app.back_to_canvas(&within);
    b.add(&line(&[label("Within").upcast_ref(), within.upcast_ref(), label("mm").upcast_ref()]), fewer);
    let whole = gtk::Button::builder().label("Whole Model").tooltip_text("Do it to all of the model at once").css_classes(["small-text"]).focus_on_click(false).valign(gtk::Align::Center).build();
    let a = app.clone();
    whole.connect_clicked(move |_| {
        if let Some(b) = a.sculpting.get() {
            carving::reshape(&a, Kind::Simplify.step(), Op::Simplify(b.within.value()));
        }
    });
    b.add(&whole, fewer);
    let _ = app.sculpting.set(Bar { width, within, setting: Cell::new(false) });
}

/// Nobody has said how far the surface may come away yet: what is usual for the model there is.
pub fn show(app: &App) {
    let Some(b) = app.sculpting.get() else { return };
    let mm = app.o.borrow().sculpt.within.or_else(|| app.pic().and_then(|p| p.ed.borrow().model().map(|m| usual(m.1))));
    if let Some(mm) = mm.filter(|mm| (mm - b.within.value()).abs() > 1e-6) {
        b.setting.set(true);
        b.within.set_value(mm);
        b.setting.set(false);
    }
}

/// The tool, with what makes fewer triangles.
pub fn simplify(app: &Rc<App>) {
    app.set_tool(Tool::Sculpt);
    app.set(|o| o.sculpt.kind = Kind::Simplify);
    app.bars.show_options(Tool::Sculpt, &app.o.borrow().clone());
    app.show_status();
}

/// What to say at the bottom for what is chosen.
pub fn hint(app: &App) -> Option<&'static str> {
    Some(match app.o.borrow().sculpt.kind {
        Kind::Grab => "Take hold of the 3D model and drag it. Shift smooths. Drag beside the model to turn it.",
        Kind::Simplify => "Draw over the 3D model where it may have fewer triangles, or press Whole Model. It keeps its looks as far as Within allows.",
        Kind::Smooth => "Draw over the 3D model to smooth it. Drag beside the model to turn it.",
        Kind::Pull | Kind::Push => return None,
    })
}
