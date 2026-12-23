//! Every control in the options row: what it is called, which tools have it, what it changes,
//! and how it shows what is set. The same controls are made a second time for Settings > Tools,
//! where they change what the toolbar is when thrivePaint starts.

use crate::{app::App, bars::*, choice::Choice, icons, sheet::Sheet};
use gtk::{gdk, glib, graphene, gsk, pango, prelude::*};
use std::rc::Rc;
use thrivepaint_core::{
    blend::BlendMode,
    editor::{Align, DrawMode, Fit, Options, Shape, Tool},
    geom::pt,
    gradient::{self, Gradient},
    open::Curve,
    pattern::Fill,
    selection::Combine,
    shapes::ShapeKind,
    stroke::{Cap, Dash},
};

const PICK_SIZES: [i32; 6] = [1, 3, 5, 11, 31, 51];

/// What a set of controls changes, and where it is told to show what is set.
pub trait Holds {
    fn change(&self, f: &dyn Fn(&mut Options));
    fn show(&self, f: Box<dyn Fn(&Options)>);
    /// The controls are being put right, not used.
    fn setting(&self) -> bool;
    /// A control was used: the keys go back where they belong.
    fn used(&self);
    /// The same for a box a number is typed into.
    fn typed(&self, s: &gtk::SpinButton);
    /// What the Color Picker does after a click, which isn't one of the tools' settings.
    fn after_pick(&self) -> u8;
    fn set_after_pick(&self, v: u8);
}

pub type H = Rc<dyn Holds>;

/// The toolbar: the settings the tools have now.
struct Toolbar(Rc<App>);

impl Holds for Toolbar {
    fn change(&self, f: &dyn Fn(&mut Options)) {
        self.0.set(|o| f(o));
    }
    fn show(&self, f: Box<dyn Fn(&Options)>) {
        self.0.bars.show(f);
    }
    fn setting(&self) -> bool {
        self.0.bars.setting()
    }
    fn used(&self) {
        self.0.keys_to_canvas();
    }
    fn typed(&self, s: &gtk::SpinButton) {
        self.0.back_to_canvas(s);
    }
    fn after_pick(&self) -> u8 {
        self.0.after_pick.get()
    }
    fn set_after_pick(&self, v: u8) {
        self.0.after_pick.set(v);
    }
}

pub fn toolbar(app: &Rc<App>) -> H {
    Rc::new(Toolbar(app.clone()))
}

/// A drop-down's pick, not one made to show what is set. Its list took the keys; they go back after.
pub fn chosen(h: &H, d: &gtk::DropDown, f: impl Fn(usize) + 'static) {
    let h2 = h.clone();
    d.connect_selected_notify(move |d| {
        if !h2.setting() {
            f(d.selected() as usize);
        }
    });
    let h2 = h.clone();
    part_of::<gtk::Popover>(d.upcast_ref()).expect("it has a list").connect_closed(move |_| h2.used());
}

/// A control that is one of a few things in a drop-down.
pub fn pick<T: Copy + PartialEq + 'static>(h: &H, tip: &str, all: &[(&str, T)], get: fn(&Options) -> T, put: fn(&mut Options, T)) -> gtk::DropDown {
    let d = drop_down(&all.iter().map(|a| a.0).collect::<Vec<_>>(), tip);
    let all: Rc<Vec<T>> = Rc::new(all.iter().map(|a| a.1).collect());
    let (of, h2) = (all.clone(), h.clone());
    chosen(h, &d, move |i| h2.change(&|o| put(o, of[i])));
    let d2 = d.clone();
    h.show(Box::new(move |o| {
        if let Some(i) = all.iter().position(|t| *t == get(o)) {
            d2.set_selected(i as u32);
        }
    }));
    d
}

/// The same as a row of buttons.
pub fn row<T: Copy + PartialEq + 'static>(h: &H, all: Vec<(gtk::ToggleButton, T)>, get: fn(&Options) -> T, put: fn(&mut Options, T)) -> gtk::Box {
    let (buttons, values): (Vec<_>, Vec<_>) = all.into_iter().unzip();
    let (b, buttons) = one_of(buttons);
    for (button, v) in buttons.iter().zip(&values) {
        let (h, v) = (h.clone(), *v);
        button.connect_toggled(move |b| {
            if b.is_active() {
                h.change(&|o| put(o, v));
                if !h.setting() {
                    h.used();
                }
            }
        });
    }
    h.show(Box::new(move |o| {
        if let Some(i) = values.iter().position(|t| *t == get(o)) {
            buttons[i].set_active(true);
        }
    }));
    b
}

/// A button that is down or not; `off` is another icon for when it isn't.
pub fn switch(h: &H, on: &'static str, off: &'static str, tip: &str, get: fn(&Options) -> bool, put: fn(&mut Options, bool)) -> gtk::ToggleButton {
    let t = icons::toggle(on, tip);
    t.set_valign(gtk::Align::Center);
    let h2 = h.clone();
    t.connect_toggled(move |b| {
        if on != off {
            b.set_child(Some(&icons::icon(if b.is_active() { on } else { off }, 20)));
        }
        let v = b.is_active();
        h2.change(&|o| put(o, v));
        if !h2.setting() {
            h2.used();
        }
    });
    let t2 = t.clone();
    h.show(Box::new(move |o| t2.set_active(get(o))));
    t
}

pub fn percent(h: &H, label: &'static str, tip: &str, get: fn(&Options) -> f64, put: fn(&mut Options, f64)) -> Sheet {
    let p = Rc::new(Percent::new(label, tip, 0.0));
    let h2 = h.clone();
    p.on_change(move |v| {
        h2.change(&|o| put(o, v));
        h2.used();
    });
    let sheet = p.sheet.clone();
    h.show(Box::new(move |o| p.set(get(o))));
    sheet
}

pub fn number(h: &H, s: &gtk::SpinButton, get: fn(&Options) -> f64, put: fn(&mut Options, f64)) {
    let h2 = h.clone();
    s.connect_value_changed(move |s| {
        let v = s.value();
        h2.change(&|o| put(o, v));
    });
    h.typed(s);
    let s = s.clone();
    h.show(Box::new(move |o| s.set_value(get(o))));
}

fn choice<T: Copy + PartialEq + 'static>(h: &H, c: &Rc<Choice>, all: Vec<T>, get: fn(&Options) -> T, put: fn(&mut Options, T)) {
    let all = Rc::new(all);
    let (h2, of) = (h.clone(), all.clone());
    c.on_change(move |i| h2.change(&|o| put(o, of[i])));
    let h2 = h.clone();
    c.button.popover().expect("it has one").connect_closed(move |_| h2.used());
    let c = c.clone();
    h.show(Box::new(move |o| {
        if let Some(i) = all.iter().position(|t| *t == get(o)) {
            c.set(i);
        }
    }));
}

pub fn icon_rows<T: Copy>(all: &[(&str, &str, T)]) -> Vec<(gtk::ToggleButton, T)> {
    all.iter().map(|(icon, tip, v)| (icons::toggle(icon, tip), *v)).collect()
}

/// A little square with the gradient itself on it.
fn gradient_face(kind: gradient::Kind) -> Sheet {
    let n = 36;
    let mid = n as f64 / 2.0;
    let (a, b) = match kind {
        gradient::Kind::Linear => (pt(2.0, mid), pt(34.0, mid)),
        _ => (pt(mid, mid), pt(34.0, mid)),
    };
    let g = Gradient { a, b, kind, repeat: gradient::Repeat::No, from: [0; 4], to: [0; 4], fade: false, smooth: true };
    let (lo, hi) = ([24.0, 60.0, 44.0], [190.0, 255.0, 222.0]);
    let px: Vec<[u8; 4]> = (0..n * n)
        .map(|i| {
            let t = g.at((i % n) as f64 + 0.5, (i / n) as f64 + 0.5);
            let c = |k: usize| (lo[k] + (hi[k] - lo[k]) * t) as u8;
            [c(0), c(1), c(2), 255]
        })
        .collect();
    let t = icons::texture(n as u32, n as u32, &px);
    let s = Sheet::new(20, 20);
    s.set_can_target(false);
    s.on_draw(move |_, s, w, h| {
        let r = graphene::Rect::new(1.0, 1.0, w - 2.0, h - 2.0);
        s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 3.0));
        s.append_texture(&t, &r);
        s.pop();
    });
    s
}

/// Two dots of each of a pattern's, dark and light.
fn fill_faces() -> impl Fn(usize, &Sheet, &gtk::Snapshot, f32, f32) {
    let tiles: Vec<gdk::Texture> = Fill::all()
        .map(|f| icons::texture(8, 8, &(0..64).map(|i| if f.on(i % 8, i / 8) { [232, 230, 224, 255] } else { [52, 52, 52, 255] }).collect::<Vec<_>>()))
        .collect();
    move |i, _, s, w, h| {
        let all = graphene::Rect::new(0.0, 0.0, w, h);
        s.push_rounded_clip(&gsk::RoundedRect::from_rect(all, 3.0));
        let tile = graphene::Rect::new(0.0, 0.0, 8.0, 8.0);
        s.push_repeat(&all, Some(&tile));
        s.append_scaled_texture(&tiles[i], gsk::ScalingFilter::Nearest, &tile);
        s.pop();
        s.pop();
    }
}

fn fonts(h: &H) -> gtk::DropDown {
    let mut names: Vec<String> = pangocairo::FontMap::default().list_families().iter().map(|f| f.name().to_string()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    let d = drop_down(&names.iter().map(String::as_str).collect::<Vec<_>>(), "Font");
    d.set_enable_search(true);
    d.set_search_match_mode(gtk::StringFilterMatchMode::Substring);
    d.set_expression(Some(&gtk::PropertyExpression::new(gtk::StringObject::static_type(), gtk::Expression::NONE, "string")));
    let name_of = |item: &glib::Object| item.downcast_ref::<gtk::ListItem>().and_then(|i| i.item()).and_downcast::<gtk::StringObject>().map(|s| s.string());
    // On the button the name, in the list with a taste of it.
    let shut = gtk::SignalListItemFactory::new();
    shut.connect_setup(|_, item| {
        let l = gtk::Label::builder().ellipsize(pango::EllipsizeMode::End).width_chars(15).max_width_chars(15).xalign(0.0).build();
        item.downcast_ref::<gtk::ListItem>().expect("a list item").set_child(Some(&l));
    });
    shut.connect_bind(move |_, item| {
        let l = item.downcast_ref::<gtk::ListItem>().and_then(|i| i.child()).and_downcast::<gtk::Label>();
        if let (Some(l), Some(n)) = (l, name_of(item)) {
            l.set_text(&n);
        }
    });
    let list = gtk::SignalListItemFactory::new();
    list.connect_setup(|_, item| {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        b.append(&gtk::Label::builder().ellipsize(pango::EllipsizeMode::End).width_chars(24).max_width_chars(24).xalign(0.0).hexpand(true).build());
        b.append(&gtk::Label::builder().label("Sample").css_classes(["dim"]).build());
        item.downcast_ref::<gtk::ListItem>().expect("a list item").set_child(Some(&b));
    });
    list.connect_bind(move |_, item| {
        let b = item.downcast_ref::<gtk::ListItem>().and_then(|i| i.child());
        if let (Some(b), Some(n)) = (b, name_of(item)) {
            if let Some(l) = b.first_child().and_downcast::<gtk::Label>() {
                l.set_text(&n);
            }
            if let Some(l) = b.last_child().and_downcast::<gtk::Label>() {
                let a = pango::AttrList::new();
                a.insert(pango::AttrString::new_family(&n));
                l.set_attributes(Some(&a));
            }
        }
    });
    d.set_factory(Some(&shut));
    d.set_list_factory(Some(&list));
    let names = Rc::new(names);
    let (of, h2) = (names.clone(), h.clone());
    chosen(h, &d, move |i| {
        if let Some(n) = of.get(i) {
            h2.change(&|o| o.letters.family = n.clone());
        }
    });
    // Enter takes the first one found.
    if let (Some(e), Some(l)) = (part_of::<gtk::SearchEntry>(d.upcast_ref()), part_of::<gtk::ListView>(d.upcast_ref())) {
        let (d, names) = (d.clone(), names.clone());
        e.connect_activate(move |e| {
            let first = l.model().and_then(|m| m.item(0)).and_downcast::<gtk::StringObject>();
            if let Some(i) = first.and_then(|f| names.iter().position(|n| *n == f.string())) {
                d.set_selected(i as u32);
            }
            if let Some(p) = e.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
                p.popdown();
            }
        });
    }
    let d2 = d.clone();
    h.show(Box::new(move |o| {
        if let Some(i) = names.iter().position(|n| *n == o.letters.family) {
            d2.set_selected(i as u32);
        }
    }));
    d
}

/// Blending has a say in everything that puts colour down.
fn blends(t: Tool, _: &Options) -> bool {
    matches!(t, Tool::Paintbrush | Tool::Pencil | Tool::Shapes | Tool::Line | Tool::Gradient | Tool::PaintBucket | Tool::Text | Tool::CloneStamp)
}

fn finds(t: Tool) -> bool {
    matches!(t, Tool::MagicWand | Tool::PaintBucket)
}

/// Where a control is on Settings > Tools, as Paint.NET groups them.
#[derive(Clone, Copy, PartialEq)]
pub enum Group {
    Brush,
    Shape,
    Selection,
    Move,
    Text,
    Gradient,
    Finding,
    Picker,
    Sampling,
    Options,
}

impl Group {
    pub const ALL: [Group; 10] = [Group::Brush, Group::Shape, Group::Selection, Group::Move, Group::Text, Group::Gradient, Group::Finding, Group::Picker, Group::Sampling, Group::Options];

    pub fn label(self) -> &'static str {
        match self {
            Group::Brush => "Brush and Fill",
            Group::Shape => "Shape and Style",
            Group::Selection => "Selection",
            Group::Move => "Move Pixels",
            Group::Text => "Text",
            Group::Gradient => "Gradient",
            Group::Finding => "Magic Wand, Paint Bucket, and Recolor",
            Group::Picker => "Color Picker",
            Group::Sampling => "Sampling",
            Group::Options => "Options",
        }
    }
}

/// The controls that are kept apart because more than the row uses them: the width, and the shape,
/// dash and line-end pickers.
pub struct Parts {
    pub size: gtk::SpinButton,
    pub shape: Rc<Choice>,
    pub caps: (Rc<Choice>, Rc<Choice>),
    pub dash: Rc<Choice>,
}

impl Parts {
    pub fn new() -> Parts {
        let (shape, dash, caps) = pickers();
        Parts { size: fine(1.0, 2000.0, 2.0, "Width in pixels"), shape, caps, dash }
    }
}

/// Where each control goes: on the toolbar, seen with the tools `When` says; on Settings > Tools, in
/// its group (none: it is there already, from another tool's part of the row).
pub type Put<'a> = &'a dyn Fn(Option<Group>, &gtk::Widget, When);

pub fn wire(app: &Rc<App>) {
    let b = &app.bars;
    let parts = Parts { size: b.size.clone(), shape: b.shape.clone(), caps: b.caps.clone(), dash: b.dash.clone() };
    controls(&toolbar(app), &parts, &|_, w, when| b.add(w, when));
}

/// Every control of the tools' settings, made for `h`.
pub fn controls(h: &H, parts: &Parts, put: Put) {
    // ---- selecting ----
    let how = Combine::ALL.map(|c| {
        let (icon, tip) = match c {
            Combine::Replace => ("Replace", "Replace the selection"),
            Combine::Add => ("Add", "Add to the selection (Ctrl)"),
            Combine::Subtract => ("Subtract", "Exclude from the selection (Alt)"),
            Combine::Intersect => ("Intersect", "Keep only where both are (Alt and the right button)"),
            Combine::Invert => ("Invert", "Invert what was selected there (Ctrl and the right button)"),
        };
        (icon, tip, c)
    });
    put(Some(Group::Selection), row(h, icon_rows(&how), |o| o.combine, |o, v| o.combine = v).upcast_ref(), |t, _| t.selects());

    let kind = drop_down(&["Any Size", "Fixed Ratio", "Fixed Size"], "What size a rectangle may have");
    let (w, ht) = (spin(1.0, 65535.0, 4.0, "Width"), spin(1.0, 65535.0, 3.0, "Height"));
    put(Some(Group::Selection), kind.upcast_ref(), |t, _| t == Tool::RectSelect);
    put(Some(Group::Selection), line(&[w.upcast_ref(), label("×").upcast_ref(), ht.upcast_ref()]).upcast_ref(), |t, o| t == Tool::RectSelect && o.size != Shape::Any);
    let sized = {
        let (kind, w, ht, h) = (kind.clone(), w.clone(), ht.clone(), h.clone());
        move || {
            let (w, ht) = (w.value(), ht.value());
            let to = [Shape::Any, Shape::Ratio(w, ht), Shape::Size(w, ht)][kind.selected() as usize % 3];
            h.change(&|o| o.size = to);
        }
    };
    for s in [&w, &ht] {
        let f = sized.clone();
        let h2 = h.clone();
        s.connect_value_changed(move |_| {
            if !h2.setting() {
                f();
            }
        });
        h.typed(s);
    }
    chosen(h, &kind, move |_| sized());
    h.show(Box::new(move |o| {
        let (at, size) = match o.size {
            Shape::Any => (0, None),
            Shape::Ratio(a, b) => (1, Some((a, b))),
            Shape::Size(a, b) => (2, Some((a, b))),
        };
        kind.set_selected(at);
        if let Some((a, b)) = size {
            w.set_value(a);
            ht.set_value(b);
        }
    }));

    let sampling = pick(h, "How pixels are made when resizing or turning", &SAMPLINGS, |o| o.sampling, |o, v| o.sampling = v);
    put(Some(Group::Move), line(&[label("Sampling").upcast_ref(), sampling.upcast_ref()]).upcast_ref(), |t, _| t == Tool::MovePixels);
    let gamma = "Gamma corrected: pixels are mixed as light, so they keep their brightness when resized or turned (off: mixed as the numbers they are stored as)";
    put(Some(Group::Move), switch(h, "gamma", "no-gamma", gamma, |o| o.gamma, |o, v| o.gamma = v).upcast_ref(), |t, _| t == Tool::MovePixels);

    // ---- shapes and lines ----
    choice(h, &parts.shape, ShapeKind::all().collect(), |o| o.shape, |o, v| o.shape = v);
    put(Some(Group::Shape), parts.shape.button.upcast_ref(), |t, _| t == Tool::Shapes);
    let modes = [
        ("outline", "Only the outline", DrawMode::Outline),
        ("filled", "Filled", DrawMode::Filled),
        ("both", "Filled, with an outline in the other color", DrawMode::Both),
    ];
    put(Some(Group::Shape), row(h, icon_rows(&modes), |o| o.draw, |o, v| o.draw = v).upcast_ref(), |t, _| t == Tool::Shapes);
    let curves = [
        ("straight", "Straight from handle to handle", Curve::Straight),
        ("spline", "A curve through every handle", Curve::Spline),
        ("bezier", "A Bézier curve: the two middle handles pull it", Curve::Bezier),
    ];
    put(Some(Group::Shape), row(h, icon_rows(&curves), |o| o.curve, |o, v| o.curve = v).upcast_ref(), |t, _| t == Tool::Line);

    number(h, &parts.size, |o| o.tip.size, |o, v| o.tip.size = v);
    put(Some(Group::Brush), line(&[label("Width").upcast_ref(), parts.size.upcast_ref()]).upcast_ref(), |t, o| t.has_tip() || t == Tool::Line || t == Tool::Shapes && o.draw != DrawMode::Filled);
    // Only with a pen there (Settings > Pen & Tablet).
    put(Some(Group::Brush), switch(h, "pressure", "pressure", "Pen pressure: pressing harder draws wider", |o| o.pressure, |o, v| o.pressure = v).upcast_ref(), |t, _| t.has_tip() && crate::settings::pen_here());
    let corner = fine(0.0, 2000.0, 10.0, "How round the corners are, in pixels");
    number(h, &corner, |o| o.corner, |o, v| o.corner = v);
    put(Some(Group::Shape), line(&[label("Corners").upcast_ref(), corner.upcast_ref()]).upcast_ref(), |t, o| t == Tool::Shapes && o.shape == ShapeKind::RoundedRectangle);
    choice(h, &parts.caps.0, Cap::ALL.to_vec(), |o| o.caps.0, |o, v| o.caps.0 = v);
    choice(h, &parts.dash, Dash::ALL.to_vec(), |o| o.dash, |o, v| o.dash = v);
    choice(h, &parts.caps.1, Cap::ALL.to_vec(), |o| o.caps.1, |o, v| o.caps.1 = v);
    put(Some(Group::Shape), parts.caps.0.button.upcast_ref(), |t, _| t == Tool::Line);
    put(Some(Group::Shape), parts.dash.button.upcast_ref(), |t, o| t == Tool::Line || t == Tool::Shapes && o.draw != DrawMode::Filled);
    put(Some(Group::Shape), parts.caps.1.button.upcast_ref(), |t, _| t == Tool::Line);
    // The same fill, where Paint.NET has it: after the shape's own settings, after a brush's.
    let fill = || {
        let fills: Vec<Fill> = Fill::all().collect();
        let c = Choice::new("Fill", fills.iter().map(|f| f.label()).collect(), &[("", fills.len())], 9, (28, 20), Rc::new(fill_faces()));
        choice(h, &c, fills, |o| o.fill, |o, v| o.fill = v);
        c
    };
    put(None, fill().button.upcast_ref(), |t, _| matches!(t, Tool::Line | Tool::Shapes | Tool::PaintBucket));

    // ---- brushes ----
    put(Some(Group::Brush), percent(h, "Hardness", "How sharp the brush's edge is", |o| o.tip.hardness, |o, v| o.tip.hardness = v).upcast_ref(), |t, _| t.has_tip());
    put(Some(Group::Brush), percent(h, "Spacing", "How far apart the brush's dabs are, as a part of its width", |o| o.tip.spacing, |o, v| o.tip.spacing = v.max(0.01)).upcast_ref(), |t, _| t.has_tip());
    put(Some(Group::Brush), fill().button.upcast_ref(), |t, _| matches!(t, Tool::Paintbrush | Tool::Eraser));
    let spline = "Smoothed path: the stroke runs as a curve through where the pointer was (off: straight from point to point, as the mouse or pen reported them)";
    put(Some(Group::Brush), switch(h, "path-smooth", "path-raw", spline, |o| o.tip.spline, |o, v| o.tip.spline = v).upcast_ref(), |t, _| t.has_tip());

    // ---- finding a colour ----
    let once = [("The color clicked", false), ("The secondary color", true)];
    let once = pick(h, "Which color is painted over", &once, |o| o.recolor_second, |o, v| o.recolor_second = v);
    put(Some(Group::Finding), line(&[label("Replace").upcast_ref(), once.upcast_ref()]).upcast_ref(), |t, _| t == Tool::Recolor);
    let spread = [("touching", "Only what touches the place clicked", false), ("global", "That color everywhere (Shift)", true)];
    put(Some(Group::Finding), row(h, icon_rows(&spread), |o| o.global, |o, v| o.global = v).upcast_ref(), |t, _| finds(t));
    let tolerance = percent(h, "Tolerance", "How different a color may be: 0% is only the same one, 100% any", |o| o.tolerance, |o, v| o.tolerance = v);
    put(Some(Group::Finding), tolerance.upcast_ref(), |t, _| finds(t) || t == Tool::Recolor);
    put(Some(Group::Finding), switch(h, "ghost", "ghost", "Tell see-through pixels apart by the color under them", |o| o.straight, |o, v| o.straight = v).upcast_ref(), |t, _| finds(t) || t == Tool::Recolor);
    let from = pick(h, "Look at the layer, or at the picture as it looks (Ctrl)", &[("Layer", false), ("Image", true)], |o| o.pick_all, |o, v| o.pick_all = v);
    put(Some(Group::Sampling), line(&[label("Sampling").upcast_ref(), from.upcast_ref()]).upcast_ref(), |t, _| finds(t) || t == Tool::ColorPicker);
    let sizes = ["Single Pixel", "3 × 3", "5 × 5", "11 × 11", "31 × 31", "51 × 51"];
    let sizes: Vec<(&str, i32)> = sizes.into_iter().zip(PICK_SIZES).collect();
    put(Some(Group::Sampling), pick(h, "How many pixels to take the average of", &sizes, |o| o.pick_size, |o, v| o.pick_size = v).upcast_ref(), |t, _| t == Tool::ColorPicker);
    let then = drop_down(&["Stay on this tool", "Back to the last tool", "Go to the Pencil"], "What happens after a click");
    let h2 = h.clone();
    chosen(h, &then, move |i| h2.set_after_pick(i as u8));
    let (h2, t) = (h.clone(), then.clone());
    h.show(Box::new(move |_| t.set_selected(h2.after_pick() as u32)));
    put(Some(Group::Picker), line(&[label("Then").upcast_ref(), then.upcast_ref()]).upcast_ref(), |t, _| t == Tool::ColorPicker);

    // ---- gradients ----
    let kinds = gradient::Kind::ALL.map(|k| (gtk::ToggleButton::builder().child(&gradient_face(k)).tooltip_text(k.label()).focus_on_click(false).css_classes(["flat", "tool"]).build(), k)).to_vec();
    put(Some(Group::Gradient), row(h, kinds, |o| o.gradient, |o, v| o.gradient = v).upcast_ref(), |t, _| t == Tool::Gradient);
    put(Some(Group::Gradient), pick(h, "What comes past the ends", &gradient::Repeat::ALL.map(|r| (r.label(), r)), |o| o.repeat, |o, v| o.repeat = v).upcast_ref(), |t, _| t == Tool::Gradient);
    let fades = [("Color", false), ("Transparency", true)];
    put(Some(Group::Gradient), pick(h, "Draw the colors, or only fade what is there by how see-through they are", &fades, |o| o.fade, |o, v| o.fade = v).upcast_ref(), |t, _| t == Tool::Gradient);

    // ---- letters ----
    put(Some(Group::Text), fonts(h).upcast_ref(), |t, _| t == Tool::Text);
    let points = fine(1.0, 2000.0, 12.0, "Font size");
    number(h, &points, |o| o.letters.size, |o, v| o.letters.size = v);
    put(Some(Group::Text), points.upcast_ref(), |t, _| t == Tool::Text);
    let units = [("Points", false), ("Fixed (96 DPI)", true)];
    put(Some(Group::Text), pick(h, "Points: 72 to an inch of the picture, by its DPI. Fixed: the same number of pixels in every picture.", &units, |o| o.letters.fixed, |o, v| o.letters.fixed = v).upcast_ref(), |t, _| t == Tool::Text);
    let style = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    style.append(&switch(h, "bold", "bold", "Bold", |o| o.letters.bold, |o, v| o.letters.bold = v));
    style.append(&switch(h, "italic", "italic", "Italic", |o| o.letters.italic, |o, v| o.letters.italic = v));
    style.append(&switch(h, "underline", "underline", "Underline", |o| o.letters.underline, |o, v| o.letters.underline = v));
    style.append(&switch(h, "strike", "strike", "Strikethrough", |o| o.letters.strike, |o, v| o.letters.strike = v));
    put(Some(Group::Text), style.upcast_ref(), |t, _| t == Tool::Text);
    let sides = [("left", "Left: the text goes right from where you click", Align::Left), ("center", "Centered on where you click", Align::Center), ("right", "Right: the text ends where you click", Align::Right)];
    put(Some(Group::Text), row(h, icon_rows(&sides), |o| o.letters.align, |o, v| o.letters.align = v).upcast_ref(), |t, _| t == Tool::Text);
    let fits = [("Smooth", Fit::Smooth), ("Sharp", Fit::Sharp), ("Sharpest", Fit::Sharpest)];
    put(Some(Group::Text), pick(h, "How letters are fitted to the pixels: as drawn, level lines sharp, or all lines sharp", &fits, |o| o.letters.fit, |o, v| o.letters.fit = v).upcast_ref(), |t, _| t == Tool::Text);

    // ---- putting colour down ----
    put(Some(Group::Options), switch(h, "smooth", "jagged", "Smooth edges (off: whole pixels only)", |o| o.tip.smooth, |o, v| o.tip.smooth = v).upcast_ref(), |t, _| t.has_tip() || t.stays_open() && t != Tool::MagicWand && !t.on_models());
    let modes: Vec<(&str, Option<BlendMode>)> = BlendMode::ALL.iter().map(|m| (m.label(), Some(*m))).chain([("Overwrite", None)]).collect();
    let blend = pick(h, "How the color goes over what is there; Overwrite replaces it, see-through and all", &modes, |o| o.blend, |o, v| o.blend = v);
    put(Some(Group::Options), line(&[label("Blend").upcast_ref(), blend.upcast_ref()]).upcast_ref(), |t, o| blends(t, o) && !(t == Tool::Gradient && o.fade));

    // ---- one for every tool, last as in Paint.NET ----
    let quality = "Selection quality, for every selection and every tool: antialiased edges (off: whole pixels only)";
    put(Some(Group::Options), switch(h, "sel-smooth", "sel-pixels", quality, |o| o.smooth_selection, |o, v| o.smooth_selection = v).upcast_ref(), |t, _| !t.on_models());
}
