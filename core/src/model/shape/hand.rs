//! The same by hand: with the mouse on a picture, as the window does it.

use super::{tests::{mesh, near, there}, *};
use std::sync::Arc;
use crate::{
    document::Document,
    editor::{Button, Editor, Options, Tool},
    geom::{pt, Mods, Pt, Rect},
    model::{Figure, Looks},
    selection::Selection,
    Px,
};

pub(in crate::model) const NONE: Mods = Mods { shift: false, ctrl: false, alt: false };
pub(in crate::model) const SHIFT: Mods = Mods { shift: true, ..NONE };
pub(in crate::model) const WHITE: Px = [255; 4];
pub(in crate::model) const BLUE: Px = [0, 0, 255, 255];
pub(in crate::model) const REACH: f64 = 6.0;

pub(in crate::model) fn select(e: &mut Editor, r: Rect) {
    e.doc.selection = Selection::rect(r, e.doc.bounds()).map(Arc::new);
}

/// What is set as the one in hand has it, as the window does.
pub(in crate::model) fn adopt(e: &Editor, t: Tool, o: &mut Options) {
    if let Some(x) = e.open().filter(|x| x.item.tool() == t) {
        o.take(t, &x.o);
    }
}

/// A picture with a plate on it: 100 by 60 by 5, seen from straight above.
pub(in crate::model) fn plate() -> Editor {
    let mut e = Editor::new(Document::new(400, 300, WHITE), "New Image");
    e.add_layer();
    select(&mut e, Rect::new(100, 100, 300, 220));
    e.fill_selection(BLUE);
    e.deselect();
    e.solid_from_layer(Looks::default()).unwrap();
    e.pose("Turn 3D Model", false, |f| f.show_so((400, 300), |f| f.look_from(0.0, 90.0, 0.0)));
    e
}

pub(in crate::model) fn model(e: &Editor) -> &Figure {
    e.doc.layer().figure().expect("there is one")
}

pub(in crate::model) fn volume(e: &Editor) -> f64 {
    let m = mesh(model(e));
    assert!(m.closed());
    m.volume()
}

pub(in crate::model) fn wait(e: &mut Editor) {
    while e.working().is_some() {
        e.collect();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

pub(in crate::model) fn drag(e: &mut Editor, t: Tool, o: &mut Options, b: Button, m: Mods, points: &[Pt]) {
    e.press(t, o, points[0], b, m, REACH);
    for p in &points[1..] {
        e.drag(o, *p, m, false);
        adopt(e, t, o);
    }
    e.release(o);
    adopt(e, t, o);
}

pub(in crate::model) fn names(e: &Editor) -> Vec<&'static str> {
    e.history.steps()[..=e.history.at()].iter().map(|s| s.name).collect()
}

pub(in crate::model) fn last(e: &Editor) -> &'static str {
    e.history.now().name
}

fn with(kind: Kind, size: D3, how: How) -> Options {
    let mut o = Options::default();
    (o.carve.kind, o.carve.size, o.carve.how) = (kind, size, how);
    o
}

pub(in crate::model) const MIDDLE: Pt = pt(200.0, 150.0);

#[test]
fn a_drawing_becomes_a_solid() {
    if !there() {
        return;
    }
    let mut e = plate();
    assert!(near(volume(&e), 30_000.0, 30.0), "{}", volume(&e));
    assert_eq!(names(&e)[3..], ["Deselect", "3D Model From Layer", "Turn 3D Model"]);
    assert_eq!((e.doc.active, e.doc.layers.len(), e.doc.layers[1].visible), (2, 3, false));
    let s = &model(&e).solid;
    assert!(s.looks.len() == 1 && s.looks[0].color == Some(BLUE) && s.looks[0].skin.is_none());
    // From a model there is none to be made, from an empty layer neither.
    assert!(e.solid_from_layer(Looks::default()).is_err_and(|e| e.contains("already")));
    e.add_layer();
    assert!(e.solid_from_layer(Looks::default()).is_err_and(|e| e.contains("nothing")));
    // A ring in two colors: round, with a hole, and both colors are on it.
    let all = e.doc.bounds();
    Arc::make_mut(&mut e.doc.layers[3]).px.edit(all, |x, y, row| {
        for (x, p) in (x..).zip(row) {
            let r = pt(x as f64 + 0.5, y as f64 + 0.5).dist(pt(200.0, 150.0));
            if (40.0..100.0).contains(&r) {
                *p = if x < 200 { BLUE } else { [255, 0, 0, 255] };
            }
        }
    });
    e.solid_from_layer(Looks::default()).unwrap();
    let ring = std::f64::consts::PI * (50.0f64.powi(2) - 20.0f64.powi(2)) * 5.0;
    assert!(near(volume(&e), ring, ring * 0.01), "{} {ring}", volume(&e));
    assert!(model(&e).solid.looks[0].skin.is_some());
    e.pose("Turn 3D Model", false, |f| f.look_from(0.0, 90.0, 0.0));
    e.sharpen();
    let seen = |x: f64| e.doc.layer().px.get((model(&e).pose.at.x + x * model(&e).pose.size) as i32, model(&e).pose.at.y as i32);
    let (l, r) = (seen(-0.6), seen(0.6));
    assert!(l[2] > 150 && l[0] < 90 && r[0] > 150 && r[2] < 90 && seen(0.0)[3] == 0, "{l:?} {r:?}");
}

#[test]
fn only_what_is_selected_becomes_one() {
    if !there() {
        return;
    }
    let mut e = Editor::new(Document::new(400, 300, WHITE), "New Image");
    select(&mut e, Rect::new(50, 50, 150, 100));
    e.solid_from_layer(Looks::default()).unwrap();
    assert!(near(volume(&e), 100.0 * 50.0 * 5.0, 100.0));
}

#[test]
fn a_hole_by_hand() {
    if !there() {
        return;
    }
    let (mut e, t) = (plate(), Tool::Solid);
    let whole = volume(&e);
    let mut o = with(Kind::Box, [10.0, 10.0, 2.0], How::CutOut);
    // A click puts it there as it is set.
    drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE]);
    assert!(e.working().is_some() && last(&e) == "Turn 3D Model");
    wait(&mut e);
    assert_eq!(last(&e), "3D Shape");
    assert!(near(volume(&e), whole - 200.0, 0.5), "{}", whole - volume(&e));
    // Other settings change it, and all of them are one step.
    o.carve.through = true;
    assert!(e.tune(&o));
    wait(&mut e);
    assert!(near(volume(&e), whole - 500.0, 0.5));
    o.carve.resize(0, 20.0);
    assert!(e.tune(&o) && !e.tune(&o));
    wait(&mut e);
    assert!(near(volume(&e), whole - 1000.0, 0.5));
    o.carve.how = How::Join;
    assert!(e.tune(&o));
    wait(&mut e);
    assert!(near(volume(&e), whole + 20.0 * 10.0 * 2.0, 0.5), "{}", volume(&e) - whole);
    assert_eq!(names(&e)[5..], ["Turn 3D Model", "3D Shape", "Change 3D Shape"]);
    // What has nothing to do with it changes nothing.
    o.carve.apart = 1.0;
    assert!(!e.tune(&o));
    // Back, and it can still be changed from there.
    e.undo(t);
    assert!(near(volume(&e), whole - 200.0, 0.5) && e.open().is_some());
    e.redo(t);
    // Pulled wider at its right handle, and moved by its middle.
    let nub = e.open().unwrap().item.nubs()[0];
    let per = model(&e).pose.size / model(&e).radius() as f64;
    drag(&mut e, t, &mut o, Button::Left, NONE, &[nub, nub + pt(5.0 * per, 0.0)]);
    wait(&mut e);
    assert!(last(&e) == "Resize 3D Shape" && near(o.carve.size[0], 30.0, 1.0), "{:?}", o.carve.size);
    let v = volume(&e);
    assert!(near(v, whole + o.carve.size[0] * 10.0 * 2.0, 0.5));
    drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE, MIDDLE + pt(20.0, 10.0)]);
    wait(&mut e);
    assert!(last(&e) == "Move 3D Shape" && near(volume(&e), v, 0.5));
    // With the keys, step by step, and all of it is one.
    let n = e.history.steps().len();
    for _ in 0..3 {
        assert!(e.nudge(t, &o, -4.0, 0.0));
        wait(&mut e);
    }
    // Faster than it goes too.
    for _ in 0..3 {
        assert!(e.nudge(t, &o, 0.0, -4.0));
    }
    wait(&mut e);
    assert_eq!((e.history.steps().len(), last(&e)), (n + 1, "Move 3D Shape"));
    assert!(near(volume(&e), v, 0.5));
    // Another click is another one, on top of what the first one left.
    let mut o = with(Kind::Cylinder, [10.0, 10.0, 2.0], How::CutOut);
    o.carve.through = true;
    drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE - pt(85.0, 45.0)]);
    e.put_down();
    assert!(last(&e) == "3D Shape" && near(volume(&e), v - std::f64::consts::PI * 125.0, 1.0), "{}", v - volume(&e));
    // All the way back there is the plate.
    while e.history.at() > 5 {
        e.undo(t);
    }
    assert!(near(volume(&e), whole, 1e-6));
}

#[test]
fn out_of_the_hand_and_into_it_again() {
    if !there() {
        return;
    }
    let (mut e, t) = (plate(), Tool::Solid);
    let whole = volume(&e);
    let mut o = with(Kind::Cylinder, [10.0, 10.0, 5.0], How::Join);
    // Dragged out from the middle: as large as it was pulled.
    let per = model(&e).pose.size / model(&e).radius() as f64;
    drag(&mut e, t, &mut o, Button::Left, SHIFT, &[MIDDLE + pt(9.0, 4.0), MIDDLE + pt(12.0 * per, 0.0)]);
    assert!(near(o.carve.size[0], 24.0, 2.0) && o.carve.size[0] == o.carve.size[1], "{:?}", o.carve.size);
    // Taken again before it is done, it is one step and the last of both.
    let nub = e.open().unwrap().item.nubs()[0];
    e.press(t, &o, nub, Button::Left, NONE, REACH);
    assert!(e.working().is_none() && e.busy());
    e.drag(&o, nub + pt(-6.0 * per, 0.0), NONE, false);
    adopt(&e, t, &mut o);
    e.release(&o);
    wait(&mut e);
    assert_eq!(names(&e)[5..], ["Turn 3D Model", "3D Shape"]);
    let [w, d, _] = o.carve.size;
    assert!(near(volume(&e), whole + std::f64::consts::PI / 4.0 * w * d * 5.0, 3.0), "{} {w} {d}", volume(&e) - whole);
    // Let go of without pulling, it goes on being done all the same.
    o.carve.how = How::CutOut;
    assert!(e.tune(&o));
    e.press(t, &o, MIDDLE, Button::Left, NONE, REACH);
    e.release(&o);
    assert!(e.working().is_some());
    wait(&mut e);
    assert!(last(&e) == "Change 3D Shape" && volume(&e) < whole);
    // Called off, it is as before.
    let v = volume(&e);
    o.carve.through = true;
    assert!(e.tune(&o));
    e.undo(t);
    assert!(e.working().is_none() && last(&e) == "Change 3D Shape" && volume(&e) == v);
    // Esc while pulling too.
    e.press(t, &o, MIDDLE, Button::Left, NONE, REACH);
    e.drag(&o, MIDDLE + pt(30.0, 0.0), NONE, false);
    e.cancel(t);
    assert!(volume(&e) == v && e.open().is_some());
}

#[test]
fn turned_while_working_on_it() {
    if !there() {
        return;
    }
    let (mut e, t) = (plate(), Tool::Solid);
    let mut o = with(Kind::Box, [10.0, 10.0, 2.0], How::Join);
    let away = pt(20.0, 20.0);
    // With nothing on it yet.
    drag(&mut e, t, &mut o, Button::Left, NONE, &[away, away + pt(30.0, 0.0)]);
    assert!(last(&e) == "Turn 3D Model" && e.open().is_none() && model(&e).pose.turn != 0.0);
    drag(&mut e, t, &mut o, Button::Right, NONE, &[away, away + pt(0.0, 30.0)]);
    assert!(last(&e) == "Roll 3D Model" && model(&e).pose.roll != 0.0, "{}", last(&e));
    e.undo(t);
    e.undo(t);
    // A click there is nothing.
    let n = e.history.steps().len();
    drag(&mut e, t, &mut o, Button::Left, NONE, &[away]);
    assert_eq!(e.history.steps().len(), n);
    // And with a shape in hand, which stays in hand and where it is on the model.
    drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE + pt(40.0, 20.0)]);
    wait(&mut e);
    let v = volume(&e);
    let spot = |e: &Editor| match &e.open().unwrap().item {
        crate::open::Item::Carve(c) => match c.what {
            What::Shape(s) => s.at,
            _ => unreachable!(),
        },
        _ => unreachable!(),
    };
    let at = spot(&e);
    drag(&mut e, t, &mut o, Button::Left, NONE, &[away, away + pt(25.0, 40.0)]);
    assert!(last(&e) == "Turn 3D Model" && spot(&e) == at && volume(&e) == v);
    o.carve.resize(2, 4.0);
    assert!(e.tune(&o));
    wait(&mut e);
    assert!(near(volume(&e), v + 200.0, 0.5));
    // What it stands on is seen from where it was turned to.
    let (f, c) = (model(&e), e.open().unwrap());
    assert_eq!((f.pose.turn, f.pose.tilt), (c.beneath().unwrap().pose.turn, c.beneath().unwrap().pose.tilt));
    drag(&mut e, t, &mut o, Button::Left, NONE, &[away]);
    assert!(e.open().is_none());
}

#[test]
fn a_cut_by_hand() {
    if !there() {
        return;
    }
    let (mut e, t) = (plate(), Tool::Cut);
    let whole = volume(&e);
    let mut o = Options::default();
    (o.carve.keep, o.carve.apart) = (Side::Lower, 0.0);
    // Down through the middle: what is left of it stays.
    drag(&mut e, t, &mut o, Button::Left, SHIFT, &[MIDDLE - pt(0.0, 100.0), MIDDLE + pt(1.0, 100.0)]);
    wait(&mut e);
    assert!(last(&e) == "3D Cut" && near(volume(&e), whole / 2.0, 1.0), "{} {:?}", volume(&e), e.said());
    assert!(near(o.carve.at, 50.0, 0.1), "{}", o.carve.at);
    o.carve.at = 25.0;
    assert!(e.tune(&o));
    wait(&mut e);
    assert!(last(&e) == "Change 3D Cut" && near(volume(&e), whole / 4.0, 1.0));
    o.carve.keep = Side::Both;
    o.carve.apart = 5.0;
    assert!(e.tune(&o));
    wait(&mut e);
    assert!(near(volume(&e), whole, 1.0) && near(model(&e).shows().1[0] as f64, 105.0, 0.01));
    // A line that doesn't meet it does nothing, and says so.
    e.put_down();
    let n = e.history.steps().len();
    drag(&mut e, t, &mut o, Button::Left, SHIFT, &[pt(5.0, 5.0), pt(300.0, 5.0)]);
    wait(&mut e);
    assert!(e.history.steps().len() == n && e.said().is_some_and(|s| s.contains("cut")));
    // A click is no line.
    drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE]);
    assert!(e.working().is_none() && e.open().is_none());
    // Level: there where it was clicked, or so far up.
    e.undo(t);
    assert_eq!(last(&e), "3D Cut");
    e.undo(t);
    (o.carve.plane, o.carve.keep) = (Plane::Level, Side::Lower);
    drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE]);
    wait(&mut e);
    o.carve.at = 2.0;
    assert!(e.tune(&o));
    wait(&mut e);
    assert!(near(volume(&e), whole * 0.4, 1.0), "{}", volume(&e));
}

#[test]
fn from_the_menu() {
    if !there() {
        return;
    }
    let mut e = plate();
    let whole = volume(&e);
    let twice = Move::scale([2.0, 1.0, 1.0]).standing(model(&e));
    assert!(e.reshape("Resize 3D Model", Op::Move(twice)));
    assert!(e.figure().is_some(), "still in hand");
    // Anything else waits for it.
    e.add_layer();
    assert_eq!(names(&e)[5..], ["Turn 3D Model", "Resize 3D Model", "New Layer"]);
    assert!(!e.reshape("Repair 3D Model", Op::Repair));
    e.undo(Tool::Model);
    assert!(near(volume(&e), whole * 2.0, 1.0));
    assert!(e.reshape("Repair 3D Model", Op::Repair));
    wait(&mut e);
    assert!(e.said().is_some() && near(volume(&e), whole * 2.0, 1.0));
}

#[test]
fn many_steps_on_a_model_fit_into_memory() {
    if !there() {
        return;
    }
    let (mut e, t) = (plate(), Tool::Solid);
    let before = e.history.bytes();
    let mut o = with(Kind::Sphere, [8.0, 8.0, 8.0], How::Join);
    drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE]);
    e.put_down();
    let n = model(&e).solid.faces.len();
    assert!(n > 2000 && e.history.bytes() - before > n * 12, "{n} {}", e.history.bytes() - before);
}

#[test]
fn laid_on_the_face_that_is_clicked() {
    if !there() {
        return;
    }
    let mut e = plate();
    e.sharpen();
    assert!(!e.lay_flat(pt(5.0, 5.0)));
    // From above there is only its top to click on: it lies on that then, as thick and as large.
    assert!(e.lay_flat(MIDDLE));
    wait(&mut e);
    assert_eq!(last(&e), "Lay 3D Model Flat");
    assert_eq!(model(&e).shows().1.map(|v| v.round()), [100.0, 60.0, 5.0]);
    // Onto its long side: as tall as it was wide.
    e.pose("Turn 3D Model", false, |f| f.show_so((400, 300), |f| f.look_from(0.0, 0.0, 0.0)));
    e.sharpen();
    assert!(e.lay_flat(model(&e).pose.at) || e.said().is_some());
    wait(&mut e);
    assert_eq!(model(&e).shows().1.map(|v| v.round()), [100.0, 5.0, 60.0], "{:?}", e.said());
    let (lo, _) = work::bounds(model(&e));
    assert!(near(lo[2], 0.0, 1e-4) && near(volume(&e), 30_000.0, 40.0), "{lo:?}");
}

#[test]
fn another_model_in_its_colors() {
    if !there() {
        return;
    }
    const RED: Px = [255, 0, 0, 255];
    const GREEN: Px = [0, 255, 0, 255];
    let t = Tool::Solid;
    // A small red plate, drawn on a layer of its own, is put on the blue one.
    let mut e = plate();
    e.add_layer();
    select(&mut e, Rect::new(0, 0, 40, 40));
    e.fill_selection(RED);
    e.deselect();
    e.solid_from_layer(Looks::default()).unwrap();
    let red = Arc::new(e.body(4).unwrap());
    e.doc.active = 2;
    let colors = |e: &Editor| {
        let s = &model(e).solid;
        let mut v: Vec<_> = s.faces.iter().map(|f| s.looks[f.look as usize].color.unwrap()).collect();
        v.sort();
        v.dedup();
        v
    };
    for (how, primary, want) in [(How::Join, false, vec![BLUE, RED]), (How::Join, true, vec![BLUE, GREEN]), (How::CutOut, false, vec![BLUE]), (How::CutOut, true, vec![BLUE, GREEN]), (How::Common, false, vec![BLUE, RED])] {
        let mut o = with(Kind::Model, [10.0; 3], how);
        o.carve.take_body(red.clone());
        (o.carve.primary, o.primary) = (primary, GREEN);
        drag(&mut e, t, &mut o, Button::Left, NONE, &[MIDDLE]);
        wait(&mut e);
        assert!(last(&e) == "3D Shape", "{how:?} {:?}", e.said());
        assert_eq!(colors(&e), want, "{how:?} {primary}");
        e.undo(t);
    }
}

#[test]
fn new_surfaces_have_the_color_round_them() {
    if !there() {
        return;
    }
    const RED: Px = [255, 0, 0, 255];
    // Blue, and red painted over its right third.
    let mut e = plate();
    e.sharpen();
    select(&mut e, Rect::new(230, 0, 400, 300));
    e.fill_selection(RED);
    e.deselect();
    assert!(model(&e).is_painted());
    let news = |e: &Editor| {
        let (s, n) = (&model(e).solid, 1);
        let mut v: Vec<_> = s.faces.iter().filter(|f| f.look >= n).map(|f| s.looks[f.look as usize].color.unwrap()).collect();
        v.sort();
        v.dedup();
        v
    };
    let like = |v: &[Px], c: Px| v.len() == 1 && (0..3).all(|i| v[0][i].abs_diff(c[i]) < 12);
    for (x, c) in [(150.0, BLUE), (270.0, RED)] {
        let mut o = with(Kind::Cylinder, [8.0; 3], How::CutOut);
        drag(&mut e, Tool::Solid, &mut o, Button::Left, NONE, &[pt(x, 150.0)]);
        wait(&mut e);
        assert!(last(&e) == "3D Shape" && like(&news(&e), c), "{x} {:?} {:?}", news(&e), e.said());
        e.undo(Tool::Solid);
        // Cut upright there, with a line whose middle lies beside the model.
        let mut o = Options::default();
        drag(&mut e, Tool::Cut, &mut o, Button::Left, SHIFT, &[pt(x, 290.0), pt(x, 85.0)]);
        wait(&mut e);
        assert!(last(&e) == "3D Cut" && like(&news(&e), c), "{x} {:?} {:?}", news(&e), e.said());
        e.undo(Tool::Cut);
    }
}
