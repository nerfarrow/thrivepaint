//! Changing the shape of 3D models: the rows of the two tools for it, how large a model is, and the work
//! that goes on beside the window meanwhile.

use crate::{app::{later, App}, bars::*, choice::path_of, figure::{self, mention, note, take_away}, icons, io, options::{self, icon_rows, number, pick, row, switch}, sculpting};
use gtk::{glib, gsk, pango, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Arc, time::Duration};
use thrivepaint_core::{
    editor::{Editor, Tool},
    geom::Pt,
    model::{shape::{form::millimeters, Body, How, Kind, Move, Op, Plane, Side, Way, What}, Figure, Looks},
    open::Item,
};

/// Work that takes longer than this is said to go on.
const SOON: Duration = Duration::from_millis(400);

pub struct Bar {
    /// The name of the other model that is put on this one.
    body: gtk::Label,
    /// Where a cut is. There is only something to set while there is one.
    at: gtk::Box,
    /// How large the model is.
    sizes: RefCell<Vec<gtk::SpinButton>>,
    lay: gtk::ToggleButton,
    /// The controls are being put right, not used.
    setting: Cell<bool>,
    watching: Cell<bool>,
    /// What was said last.
    said: glib::WeakRef<gtk::Box>,
}

// ---- the rows ----

fn millimeter(tip: &str) -> gtk::SpinButton {
    fine(0.01, 100_000.0, 10.0, tip)
}

fn solid(t: Tool) -> bool {
    t == Tool::Solid
}

pub fn wire(app: &Rc<App>) {
    let tb = options::toolbar(app);
    let b = &app.bars;

    // ---- a shape ----
    let kinds = drop_down(&Kind::ALL.map(|k| k.label()), "What is put on the 3D model or taken out of it");
    on_pick(app, &kinds, |a, i| choose(a, Kind::ALL[i]));
    let k = kinds.clone();
    b.show(move |o| k.set_selected(Kind::ALL.iter().position(|k| *k == o.carve.kind).unwrap_or(0) as u32));
    b.add(&kinds, |t, _| solid(t));

    let body = gtk::Label::builder().ellipsize(pango::EllipsizeMode::End).max_width_chars(16).build();
    let others = gtk::MenuButton::builder().child(&body).always_show_arrow(true).focus_on_click(false).valign(gtk::Align::Center).css_classes(["choice"]).tooltip_text("Which other model: one of this picture, or one from a file").build();
    let a = app.clone();
    others.set_create_popup_func(move |m| m.set_popover(Some(&list_of_others(&a))));
    b.add(&others, |t, o| solid(t) && o.carve.kind == Kind::Model);

    let ways = [
        ("shape-cut", "Cut it out of the model", How::CutOut),
        ("shape-join", "Add it to the model", How::Join),
        ("shape-common", "Keep only what is in both, the model and the shape", How::Common),
    ];
    b.add(&row(&tb, icon_rows(&ways), |o| o.carve.how, |o, v| o.carve.how = v), |t, _| solid(t));

    let size = [millimeter("Width in mm"), millimeter("Depth in mm: the other way across"), millimeter("Height in mm: how far it goes out of the surface or into it")];
    for (i, s) in size.iter().enumerate() {
        s.set_width_chars(5);
        let a = app.clone();
        s.connect_value_changed(move |s| {
            let v = s.value();
            a.set(|o| if (o.carve.size[i] - v).abs() > 0.004 { o.carve.resize(i, v) });
            // Another model keeps its proportions.
            if !a.bars.setting() && a.o.borrow().carve.kind == Kind::Model {
                show_row(&a);
            }
        });
        app.back_to_canvas(s);
        let s = s.clone();
        b.show(move |o| s.set_value(o.carve.size[i]));
    }
    let [w, d, h] = &size;
    b.add(&line(&[label("Size").upcast_ref(), w.upcast_ref(), label("×").upcast_ref(), d.upcast_ref()]), |t, _| solid(t));
    b.add(&line(&[label("×").upcast_ref(), h.upcast_ref()]), |t, o| solid(t) && !o.carve.all_through());
    b.add(&label("mm"), |t, _| solid(t));
    b.add(&switch(&tb, "through", "through", "All the way through the model", |o| o.carve.through, |o, v| o.carve.through = v), |t, o| solid(t) && o.carve.may_go_through());

    let kinds: [(Kind, When); 4] = [
        (Kind::RoundedBox, |t, o| solid(t) && o.carve.kind == Kind::RoundedBox),
        (Kind::Cone, |t, o| solid(t) && o.carve.kind == Kind::Cone),
        (Kind::Tube, |t, o| solid(t) && o.carve.kind == Kind::Tube),
        (Kind::ScrewHole, |t, o| solid(t) && o.carve.kind == Kind::ScrewHole),
    ];
    for (i, (kind, when)) in kinds.into_iter().enumerate() {
        let (name, tip) = kind.extra().expect("these have one");
        let s = fine(0.0, 100_000.0, 2.0, tip);
        s.set_width_chars(5);
        let a = app.clone();
        s.connect_value_changed(move |s| a.set(|o| o.carve.extra[i] = s.value()));
        app.back_to_canvas(&s);
        b.add(&line(&[label(name).upcast_ref(), s.upcast_ref()]), when);
        b.show(move |o| s.set_value(o.carve.extra[i]));
    }

    let directions = [("Out of the Surface", Way::Surface), ("Straight Up", Way::Up), ("Toward Me", Way::Me)];
    b.add(&pick(&tb, "Which way it goes: out of the surface where it stands, up as the model stands, or towards where you look from", &directions, |o| o.carve.way, |o, v| o.carve.way = v), |t, _| solid(t));
    let turn = fine(-180.0, 180.0, 0.0, "Turned by so many degrees; dragging it with the right button does that too");
    turn.set_width_chars(5);
    turn.set_wrap(true);
    number(&tb, &turn, |o| o.carve.turn, |o, v| o.carve.turn = v);
    b.add(&line(&[label("Turn").upcast_ref(), turn.upcast_ref()]), |t, _| solid(t));

    // ---- a cut ----
    let planes = [("As Drawn", Plane::Drawn), ("Level", Plane::Level), ("Left and Right", Plane::Sides), ("Front and Back", Plane::Front)];
    b.add(&pick(&tb, "How it is cut: along a line you draw, level, or upright into left and right or front and back. Those go where you click.", &planes, |o| o.carve.plane, |o, v| o.carve.plane = v), |t, _| t == Tool::Cut);
    let keep = [
        ("keep-both", "Keep both sides, each as a part of its own", Side::Both),
        ("keep-upper", "Keep only the upper side, or the right one of an upright cut", Side::Upper),
        ("keep-lower", "Keep only the lower side, or the left one of an upright cut", Side::Lower),
    ];
    b.add(&row(&tb, icon_rows(&keep), |o| o.carve.keep, |o, v| o.carve.keep = v), |t, _| t == Tool::Cut);
    let at = fine(-100_000.0, 100_000.0, 0.0, "How far the cut is from where the model begins, in mm");
    at.set_width_chars(6);
    number(&tb, &at, |o| o.carve.at, |o, v| if (o.carve.at - v).abs() > 0.004 { o.carve.at = v });
    let at = line(&[label("At").upcast_ref(), at.upcast_ref(), label("mm").upcast_ref()]);
    let held = gtk::Box::builder().build();
    held.append(&at);
    b.add(&held, |t, _| t == Tool::Cut);
    let apart = fine(0.0, 100_000.0, 5.0, "How far apart both sides are moved, in mm, so that each can be got at");
    apart.set_width_chars(5);
    number(&tb, &apart, |o| o.carve.apart, |o, v| o.carve.apart = v);
    b.add(&line(&[label("Apart").upcast_ref(), apart.upcast_ref(), label("mm").upcast_ref()]), |t, o| t == Tool::Cut && o.carve.keep == Side::Both);

    let colors = [("Color Around", false), ("Primary Color", true)];
    let color = pick(&tb, "What color new surfaces get: that of the model there, or the primary color", &colors, |o| o.carve.primary, |o, v| o.carve.primary = v);
    b.add(&color, |t, _| matches!(t, Tool::Solid | Tool::Cut));

    let bar = Bar { body, at, sizes: RefCell::default(), lay: icons::toggle("lay-flat", "Lay flat: then click the face of the model it is to stand on"), setting: Cell::new(false), watching: Cell::new(false), said: glib::WeakRef::new() };
    let _ = app.carving.set(bar);
}

/// Puts the row the way the settings are.
fn show_row(app: &App) {
    app.bars.show_options(app.tool.get(), &app.o.borrow().clone());
}

/// Takes the settings over from what is in hand while it is pulled at.
pub fn follow(app: &App) {
    let t = app.tool.get();
    let of = app.pic().and_then(|p| p.ed.borrow().open().filter(|x| x.item.tool() == t).map(|x| x.o.clone()));
    if let Some(of) = of {
        app.o.borrow_mut().take(t, &of);
        show_row(app);
    }
}

fn choose(app: &Rc<App>, kind: Kind) {
    if kind != Kind::Model {
        app.set(|o| o.carve.choose(kind));
        // It can bring other sizes with it.
        return show_row(app);
    }
    if let Some(b) = app.o.borrow().carve.body.clone() {
        app.set(|o| o.carve.take_body(b));
        return show_row(app);
    }
    let first = app.pic().and_then(|p| p.ed.borrow().others().first().cloned());
    match first {
        Some((i, _)) => take_layer(app, i),
        None => from_file(app),
    }
}

/// The models on other layers, and files.
fn list_of_others(app: &Rc<App>) -> gtk::Popover {
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["board"]).build();
    let over = gtk::Popover::builder().child(&list).build();
    let add = |name: &str, f: Box<dyn Fn(&Rc<App>)>| {
        let l = gtk::Label::builder().label(name).xalign(0.0).ellipsize(pango::EllipsizeMode::End).max_width_chars(40).build();
        let b = gtk::Button::builder().child(&l).css_classes(["flat", "tool", "words"]).focus_on_click(false).build();
        let (a, o) = (app.clone(), over.downgrade());
        b.connect_clicked(move |_| {
            o.upgrade().iter().for_each(|o| o.popdown());
            f(&a);
        });
        list.append(&b);
    };
    for (i, name) in app.pic().map(|p| p.ed.borrow().others()).unwrap_or_default() {
        add(&name, Box::new(move |a| take_layer(a, i)));
    }
    add("From File…", Box::new(from_file));
    let a = app.clone();
    over.connect_closed(move |_| a.keys_to_canvas());
    over
}

fn take_layer(app: &Rc<App>, i: usize) {
    let of = app.pic().and_then(|p| {
        let e = p.ed.borrow();
        let l = e.doc.layers.get(i)?;
        Some((l.name.clone(), l.figure()?.clone()))
    });
    let a = app.clone();
    glib::spawn_future_local(async move {
        match of {
            Some((name, f)) => take(&a, name, f).await,
            None => show_row(&a),
        }
    });
}

fn from_file(app: &Rc<App>) {
    let a = app.clone();
    glib::spawn_future_local(async move {
        let Some(path) = io::choose(&a, "Open 3D Model", true).await.into_iter().next() else { return show_row(&a) };
        let name = figure::stem(&path);
        match figure::read(&a, &path).await {
            Some(Ok(solid)) => {
                a.folder.replace(path.parent().map(|p| p.to_path_buf()));
                let f = Figure::new(solid, (64, 64), Looks::default());
                take(&a, name, Arc::new(f)).await;
            }
            Some(Err(e)) => say(&a, &format!("{name}: {e}")),
            None => {}
        }
        show_row(&a);
    });
}

/// Gets another model ready to be put on this one.
async fn take(app: &Rc<App>, name: String, f: Arc<Figure>) {
    match later(move || Body::of(name, &f)).await {
        Ok(Ok(b)) => app.set(|o| o.carve.take_body(Arc::new(b))),
        Ok(Err(e)) => say(app, &e),
        Err(()) => say(app, "Something went wrong with that model."),
    }
    show(app);
    show_row(app);
}

// ---- how large a model is ----

/// Behind how large it is: the same in numbers that can be changed.
pub fn sizes(about: &gtk::Label) -> (gtk::MenuButton, Vec<gtk::SpinButton>, gtk::ToggleButton) {
    let board = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["board"]).build();
    let spins: Vec<gtk::SpinButton> = ["X", "Y", "Z"].iter().map(|n| {
        let s = fine(0.001, 1e9, 1.0, &format!("How large the model is along {n}, in mm"));
        s.set_width_chars(9);
        board.append(&line(&[gtk::Label::builder().label(*n).xalign(0.0).hexpand(true).css_classes(["dim"]).build().upcast_ref(), s.upcast_ref(), label("mm").upcast_ref()]));
        s
    }).collect();
    let words = gtk::Box::builder().spacing(6).build();
    words.append(&icons::icon("lock", 18));
    words.append(&gtk::Label::new(Some("Keep Proportions")));
    let lock = gtk::ToggleButton::builder().child(&words).active(true).focus_on_click(false).css_classes(["flat", "tool"]).tooltip_text("All three change together").build();
    board.append(&lock);
    let over = gtk::Popover::builder().child(&board).build();
    (gtk::MenuButton::builder().child(about).always_show_arrow(true).focus_on_click(false).valign(gtk::Align::Center).css_classes(["choice"]).tooltip_text("How large the model itself is: click to change that").popover(&over).build(), spins, lock)
}

/// What they do, once the row they are in is there.
pub fn wire_sizes(app: &Rc<App>, spins: Vec<gtk::SpinButton>, lock: &gtk::ToggleButton) {
    for (i, s) in spins.iter().enumerate() {
        let (a, lock) = (app.clone(), lock.clone());
        s.connect_value_changed(move |s| {
            let Some((f, now)) = now(&a).filter(|_| !a.carving.get().is_none_or(|b| b.setting.get())) else { return };
            let k = s.value() / now[i];
            if now[i] <= 0.0 || !k.is_finite() || (s.value() - now[i]).abs() < 0.0051 {
                return;
            }
            let to = std::array::from_fn(|j| if j == i || lock.is_active() { k } else { 1.0 });
            reshape(&a, "Resize 3D Model", Op::Move(Move::scale(to).standing(&f)));
        });
    }
    if let Some(p) = spins[0].ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
        let a = app.clone();
        p.connect_closed(move |_| a.keys_to_canvas());
    }
    app.carving.get().iter().for_each(|b| drop(b.sizes.replace(spins.clone())));
}

/// The button for what it is to stand on.
pub fn lay(app: &Rc<App>) -> gtk::ToggleButton {
    let b = app.carving.get().expect("wired before").lay.clone();
    b.set_valign(gtk::Align::Center);
    let a = app.clone();
    b.connect_toggled(move |_| {
        a.keys_to_canvas();
        a.show_status();
    });
    b
}

/// The model in hand and how large it is, in millimeters.
fn now(app: &App) -> Option<(Figure, [f64; 3])> {
    let pic = app.pic()?;
    let f = pic.ed.borrow().figure()?.clone();
    let k = millimeters(f.solid.unit);
    let size = f.shows().1.map(|v| v as f64 * k);
    Some((f, size))
}

// ---- the menu ----

pub fn reshape(app: &Rc<App>, name: &'static str, op: Op) {
    let Some(pic) = app.pic() else { return };
    {
        let mut e = pic.ed.borrow_mut();
        // One that isn't on the layer being worked on is meant too, if there is no other.
        if let Some(i) = e.model().map(|m| m.0).filter(|i| *i != e.doc.active) {
            e.set_active(i);
        }
        e.reshape(name, op);
    }
    app.changed();
}

/// Says whether it was one of these.
pub fn run(app: &Rc<App>, id: &str) -> bool {
    let axis = |i: usize| -> [f64; 3] { std::array::from_fn(|j| (i == j) as u8 as f64) };
    let turned = |name: &'static str, m: Move| {
        let f = app.pic().and_then(|p| p.ed.borrow().model().map(|m| m.1.clone()));
        if let Some(f) = f {
            reshape(app, name, Op::Move(m.standing(&f)));
        }
    };
    match id {
        "model-open" => figure::choose(app),
        "model-from-layer" => from_layer(app),
        "model-lay" => {
            app.set_tool(Tool::Model);
            app.carving.get().iter().for_each(|b| b.lay.set_active(true));
        }
        "model-turn-x" => turned("Rotate 3D Model 90°", Move::turn(axis(0), 90.0)),
        "model-turn-y" => turned("Rotate 3D Model 90°", Move::turn(axis(1), 90.0)),
        "model-turn-z" => turned("Rotate 3D Model 90°", Move::turn(axis(2), 90.0)),
        "model-mirror-x" => turned("Mirror 3D Model", Move::scale([-1.0, 1.0, 1.0])),
        "model-mirror-y" => turned("Mirror 3D Model", Move::scale([1.0, -1.0, 1.0])),
        "model-mirror-z" => turned("Mirror 3D Model", Move::scale([1.0, 1.0, -1.0])),
        "model-repair" => reshape(app, "Repair 3D Model", Op::Repair),
        "model-split" => reshape(app, "Split into Parts", Op::Split),
        "model-colors" => by_color(app),
        "model-melt" => reshape(app, "Join All Parts", Op::Melt),
        "model-simplify" => sculpting::simplify(app),
        "model-drop" => reshape(app, "Delete Part", Op::Drop),
        _ => return false,
    }
    true
}

/// A layer for each of its colors, which turn and move as one.
fn by_color(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let (had, n) = {
        let mut e = pic.ed.borrow_mut();
        if let Some(i) = e.model().map(|m| m.0).filter(|i| *i != e.doc.active) {
            e.set_active(i);
        }
        (e.model().is_some(), e.split_colors())
    };
    match (had, n) {
        (false, _) => say(app, "There is no 3D model to split."),
        (true, 0) => say(app, "Its file doesn't give it two colors or more: there is nothing to split."),
        (true, n) => {
            app.set_tool(Tool::Model);
            say(app, &format!("{n} layers, one for each color. Turned, moved or changed, they all are."));
        }
    }
    app.changed();
}

fn from_layer(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let looks = figure::looks(app);
    let made = pic.ed.borrow_mut().solid_from_layer(looks);
    match made {
        Ok(()) => {
            app.set_tool(Tool::Model);
            app.show_settings();
        }
        Err(e) => say(app, &e),
    }
    app.changed();
}

/// Whether the next click on a model is where it is to stand on. Does that, if it is.
pub fn laid(app: &Rc<App>, p: Pt) -> bool {
    let Some(b) = app.carving.get().filter(|b| b.lay.is_active()) else { return false };
    let done = app.pic().is_some_and(|pic| pic.ed.borrow_mut().lay_flat(p));
    if done {
        b.lay.set_active(false);
        app.changed();
    }
    true
}

/// It is the model that is clicked on next, not what is done to it.
pub fn laying(app: &App) -> bool {
    app.tool.get() == Tool::Model && app.carving.get().is_some_and(|b| b.lay.is_active())
}

// ---- what goes on beside the window ----

/// Says one thing at a time: the next one takes its place.
fn say(app: &App, text: &str) {
    let Some(b) = app.carving.get() else { return };
    b.said.upgrade().iter().for_each(take_away);
    b.said.set(mention(app, text).as_ref());
}

/// Everything here as it is now; and work that was begun is waited for.
pub fn show(app: &Rc<App>) {
    let Some(b) = app.carving.get() else { return };
    let Some(pic) = app.pic() else { return };
    let (cut, working, said) = {
        let mut e = pic.ed.borrow_mut();
        let cut = e.open().is_some_and(|x| matches!(&x.item, Item::Carve(c) if matches!(c.what, What::Cut { .. })));
        (cut, e.working().is_some(), e.said())
    };
    b.at.set_visible(cut);
    b.body.set_text(app.o.borrow().carve.body.as_ref().map_or("Choose…", |b| &b.name));
    if let Some(s) = said {
        say(app, &s);
    }
    if app.tool.get() == Tool::Model {
        if let Some((_, size)) = now(app) {
            b.setting.set(true);
            for (s, v) in b.sizes.borrow().iter().zip(size) {
                if (s.value() - v).abs() > 0.0005 {
                    s.set_value(v);
                }
            }
            b.setting.set(false);
        }
    } else {
        b.lay.set_active(false);
    }
    sculpting::show(app);
    if working && !b.watching.replace(true) {
        watch(app);
    }
}

fn watch(app: &Rc<App>) {
    let cancel = gtk::Button::builder().label("Cancel").css_classes(["small-text"]).focus_on_click(false).valign(gtk::Align::Center).build();
    let card = note(app, "Working…", &cancel);
    card.iter().for_each(|c| c.0.set_visible(false));
    let a = app.clone();
    cancel.connect_clicked(move |_| stop(&a));
    let a = app.clone();
    glib::timeout_add_local(Duration::from_millis(15), move || {
        let pic = a.pic();
        if pic.as_ref().is_some_and(|p| p.ed.borrow_mut().collect()) {
            // What was said about the last one is past.
            a.carving.get().iter().for_each(|b| b.said.upgrade().iter().for_each(take_away));
            a.changed();
        }
        let (since, busy) = pic.map_or((None, false), |p| (p.ed.borrow().working(), p.ed.borrow().busy()));
        if let (Some(since), Some((card, words))) = (since, &card) {
            card.set_visible(since > SOON);
            if since.as_secs() >= 3 {
                words.set_text(&format!("Working… {} s", since.as_secs()));
            }
        }
        if since.is_some() || busy {
            return glib::ControlFlow::Continue;
        }
        card.iter().for_each(|c| take_away(&c.0));
        a.carving.get().iter().for_each(|b| b.watching.set(false));
        glib::ControlFlow::Break
    });
}

/// Calls it off.
fn stop(app: &Rc<App>) {
    if app.pic().is_some_and(|p| p.ed.borrow_mut().call_off(app.tool.get())) {
        app.show_settings();
        app.changed();
    }
}

// ---- on the canvas ----

/// Where the shape or the cut is, as lines.
pub fn draw(s: &gtk::Snapshot, item: &Item, at: impl Fn(Pt) -> Pt) {
    let Item::Carve(c) = item else { return };
    let lines: Vec<Vec<Pt>> = c.wire().into_iter().map(|l| l.into_iter().map(&at).filter(|p| p.x.is_finite() && p.y.is_finite()).collect::<Vec<_>>()).filter(|l| l.len() > 1).collect();
    if matches!(c.what, What::Cut { .. }) {
        s.append_fill(&path_of(&lines), gsk::FillRule::EvenOdd, &icons::GREEN.with_alpha(0.14));
    }
    let b = gsk::PathBuilder::new();
    for l in &lines {
        b.move_to(l[0].x as f32, l[0].y as f32);
        l[1..].iter().for_each(|p| b.line_to(p.x as f32, p.y as f32));
    }
    let path = b.to_path();
    s.append_stroke(&path, &gsk::Stroke::new(3.0), &gtk::gdk::RGBA::new(0.05, 0.05, 0.05, 0.4));
    s.append_stroke(&path, &gsk::Stroke::new(1.2), &icons::GREEN);
    if let What::Cut { line: Some((a, b)), .. } = &c.what {
        let (a, b) = (at(*a), at(*b));
        let line = gsk::PathBuilder::new();
        line.move_to(a.x as f32, a.y as f32);
        line.line_to(b.x as f32, b.y as f32);
        let line = line.to_path();
        s.append_stroke(&line, &gsk::Stroke::new(3.5), &gtk::gdk::RGBA::new(0.05, 0.05, 0.05, 0.6));
        s.append_stroke(&line, &gsk::Stroke::new(1.5), &gtk::gdk::RGBA::WHITE);
    }
}

/// Whether a drag from there turns the model with one of the tools that do something else to it.
pub fn turns(app: &App, ed: &Editor, p: Pt) -> bool {
    let on = ed.doc.layers.iter().any(|l| l.visible && l.figure().is_some() && l.px.get(p.x.floor() as i32, p.y.floor() as i32)[3] > 0);
    !on && ed.model().is_some() && (matches!(app.tool.get(), Tool::Solid | Tool::Sculpt) || app.o.borrow().carve.plane != Plane::Drawn)
}
