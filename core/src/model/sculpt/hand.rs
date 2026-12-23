//! The same by hand: with the mouse on a picture, as the window does it.

use super::*;
use crate::{
    document::Document,
    editor::{Button, Editor, Options, Tool},
    model::shape::{hand::{adopt, drag, last, model, names, plate, select, volume, BLUE, MIDDLE, NONE, REACH, SHIFT, WHITE}, tests::there},
    Px,
};

const T: Tool = Tool::Sculpt;
const RED: Px = [255, 0, 0, 255];
const OVER: [Pt; 3] = [pt(160.0, 140.0), pt(200.0, 150.0), pt(240.0, 160.0)];

fn with(kind: Kind) -> Options {
    let mut o = Options::default();
    (o.sculpt.kind, o.sculpt.width, o.sculpt.strength) = (kind, 40.0, 1.0);
    o
}

fn flat(e: &Editor) -> Vec<Px> {
    e.doc.flat().to_pixels()
}

#[test]
fn every_stroke_is_a_step() {
    if !there() {
        return;
    }
    let mut e = plate();
    e.sharpen();
    let whole = volume(&e);
    let before = flat(&e);
    let at = e.history.at();
    drag(&mut e, T, &mut with(Kind::Pull), Button::Left, NONE, &OVER);
    assert_eq!((last(&e), e.history.at()), ("Pull 3D Model", at + 1));
    let more = volume(&e);
    assert!(more > whole + 300.0, "{whole} {more}");
    assert!(e.open().is_none() && !e.busy());
    // The other button does the opposite, Shift smooths.
    drag(&mut e, T, &mut with(Kind::Pull), Button::Right, NONE, &OVER);
    assert_eq!(last(&e), "Push 3D Model");
    let less = volume(&e);
    assert!(less < more - 300.0, "{more} {less}");
    drag(&mut e, T, &mut with(Kind::Push), Button::Right, NONE, &OVER);
    assert_eq!(last(&e), "Pull 3D Model");
    drag(&mut e, T, &mut with(Kind::Pull), Button::Left, SHIFT, &OVER);
    assert_eq!(last(&e), "Smooth 3D Model");
    drag(&mut e, T, &mut with(Kind::Grab), Button::Left, NONE, &OVER);
    assert_eq!(last(&e), "Grab 3D Model");
    let n = model(&e).solid.triangles();
    drag(&mut e, T, &mut with(Kind::Simplify), Button::Left, NONE, &OVER);
    assert_eq!(last(&e), "Simplify 3D Model");
    assert!(model(&e).solid.triangles() < n);
    let (after, end) = (volume(&e), e.history.at());
    assert_eq!(names(&e)[at + 1..], ["Pull 3D Model", "Push 3D Model", "Pull 3D Model", "Smooth 3D Model", "Grab 3D Model", "Simplify 3D Model"]);
    for _ in at..end {
        e.undo(T);
    }
    assert_eq!(volume(&e), whole);
    assert!(flat(&e) == before);
    for _ in at..end {
        e.redo(T);
    }
    assert_eq!(volume(&e), after);
}

#[test]
fn it_looks_while_it_is_worked_on_as_it_does_after() {
    if !there() {
        return;
    }
    let (mut e, o) = (plate(), with(Kind::Pull));
    e.sharpen();
    e.take_dirty();
    let before = flat(&e);
    e.press(T, &o, OVER[0], Button::Left, NONE, REACH);
    assert!(e.busy() && e.sculpting());
    let mut seen = before.clone();
    for p in &OVER[1..] {
        e.drag(&o, *p, NONE, false);
        let dirty = e.take_dirty();
        let now = flat(&e);
        assert!(!dirty.is_empty());
        let wrong = (0..now.len()).find(|i| now[*i] != seen[*i] && !dirty.contains((i % 400) as i32, (i / 400) as i32));
        assert!(wrong.is_none(), "{wrong:?} {dirty:?}");
        seen = now;
        assert!(e.status().is_some_and(|s| s.ends_with("triangles")), "{:?}", e.status());
        // Nobody draws it finely in the middle of that.
        assert!(e.wanted().is_none());
    }
    e.release(&o);
    let dirty = e.take_dirty();
    let now = flat(&e);
    assert!((0..now.len()).all(|i| now[i] == seen[i] || dirty.contains((i % 400) as i32, (i / 400) as i32)));
    assert!(e.wanted().is_some());
    e.sharpen();
    let fine = flat(&e);
    let off = (0..now.len()).filter(|i| (0..3).any(|k| now[*i][k].abs_diff(fine[*i][k]) > 24)).count();
    assert!(off < 400, "{off}");
    assert!(fine != before);
}

#[test]
fn called_off() {
    if !there() {
        return;
    }
    let (mut e, o) = (plate(), with(Kind::Push));
    e.sharpen();
    let (whole, before, at) = (volume(&e), flat(&e), e.history.at());
    e.press(T, &o, OVER[0], Button::Left, NONE, REACH);
    e.drag(&o, OVER[2], NONE, false);
    e.take_dirty();
    assert!(flat(&e) != before);
    e.cancel(T);
    assert!(!e.busy() && flat(&e) == before && volume(&e) == whole && e.history.at() == at);
    // A click with one that has to be dragged is nothing, and a plate has nothing to simplify.
    drag(&mut e, T, &mut with(Kind::Grab), Button::Left, NONE, &OVER[..1]);
    drag(&mut e, T, &mut with(Kind::Simplify), Button::Left, NONE, &OVER);
    assert!(flat(&e) == before && volume(&e) == whole && e.history.at() == at && !e.busy());
    // A click with one that hasn't is.
    drag(&mut e, T, &mut with(Kind::Push), Button::Left, NONE, &OVER[..1]);
    assert_eq!(last(&e), "Push 3D Model");
    assert!(volume(&e) < whole - 20.0);
}

#[test]
fn turned_from_beside_it() {
    if !there() {
        return;
    }
    let (mut e, mut o) = (plate(), with(Kind::Pull));
    let (whole, at) = (volume(&e), e.history.at());
    let was = model(&e).pose;
    drag(&mut e, T, &mut o, Button::Left, NONE, &[pt(20.0, 20.0), pt(60.0, 50.0)]);
    assert_eq!((last(&e), e.history.at()), ("Turn 3D Model", at + 1));
    assert!(model(&e).pose != was && volume(&e) == whole && e.open().is_none());
    drag(&mut e, T, &mut o, Button::Right, NONE, &[pt(20.0, 20.0), pt(60.0, 90.0)]);
    assert_eq!(last(&e), "Roll 3D Model");
    // Only a click there is nothing.
    let at = e.history.at();
    drag(&mut e, T, &mut o, Button::Left, NONE, &[pt(20.0, 20.0)]);
    assert!(e.history.at() == at && e.open().is_none() && !e.busy());
    // Right after it was turned there is nothing to wait for.
    drag(&mut e, T, &mut o, Button::Left, NONE, &[MIDDLE, pt(210.0, 155.0)]);
    assert_eq!(last(&e), "Pull 3D Model");
    assert!(volume(&e) > whole);
}

#[test]
fn where_there_is_no_model_nothing_happens() {
    let (mut e, mut o) = (Editor::new(Document::new(400, 300, WHITE), "New Image"), with(Kind::Pull));
    drag(&mut e, T, &mut o, Button::Left, NONE, &OVER);
    adopt(&e, T, &mut o);
    assert!(names(&e) == ["New Image"] && !e.busy() && flat(&e).iter().all(|p| *p == WHITE));
}

#[test]
fn only_where_it_is_selected() {
    if !there() {
        return;
    }
    let mut e = plate();
    e.sharpen();
    let before = flat(&e);
    select(&mut e, Rect::new(0, 0, 200, 300));
    drag(&mut e, T, &mut with(Kind::Pull), Button::Left, NONE, &OVER);
    assert_eq!(last(&e), "Pull 3D Model");
    e.sharpen();
    let after = flat(&e);
    let changed = |x0: usize, x1: usize| (0..after.len()).filter(|i| (x0..x1).contains(&(i % 400)) && after[*i] != before[*i]).count();
    assert!(changed(0, 200) > 400 && changed(203, 400) < 40, "{} {}", changed(0, 200), changed(203, 400));
}

#[test]
fn what_was_painted_on_it_goes_along_and_it_can_be_painted_again() {
    if !there() {
        return;
    }
    let mut e = plate();
    let mut b = Options { primary: RED, ..Options::default() };
    b.tip.size = 30.0;
    drag(&mut e, Tool::Paintbrush, &mut b, Button::Left, NONE, &OVER);
    assert_eq!(last(&e), "Paintbrush");
    let red = |e: &mut Editor| {
        e.sharpen();
        flat(e).iter().filter(|p| p[0] > 120 && p[2] < 90).count()
    };
    let was = red(&mut e);
    assert!(was > 2000, "{was}");
    drag(&mut e, T, &mut with(Kind::Grab), Button::Left, NONE, &[MIDDLE, pt(210.0, 170.0)]);
    let now = red(&mut e);
    assert!(now > was / 2 && now < was * 2, "{was} {now}");
    drag(&mut e, Tool::Paintbrush, &mut b, Button::Left, NONE, &[pt(120.0, 200.0), pt(280.0, 200.0)]);
    assert_eq!(last(&e), "Paintbrush");
    assert!(red(&mut e) > now + 2000);
    assert!(model(&e).solid.looks[0].color == Some(BLUE));
}

#[test]
fn it_does_not_matter_how_often_somebody_looks() {
    if !there() {
        return;
    }
    let points: Vec<Pt> = (0..=40).map(|i| pt(120.0 + i as f64 * 4.0, 120.0 + i as f64 * 1.5)).collect();
    for kind in Kind::ALL {
        let [one, many] = [false, true].map(|often| {
            let (mut e, o) = (plate(), with(kind));
            if kind == Kind::Simplify {
                // Something to do for it.
                drag(&mut e, T, &mut with(Kind::Pull), Button::Left, NONE, &points);
            }
            e.sharpen();
            e.press(T, &o, points[0], Button::Left, NONE, REACH);
            for p in &points[1..] {
                e.drag(&o, *p, NONE, false);
                if often {
                    e.take_dirty();
                }
            }
            e.release(&o);
            assert_eq!(last(&e), kind.step());
            (volume(&e), model(&e).solid.triangles())
        });
        assert!((one.0 - many.0).abs() < 1.0 && one.1.abs_diff(many.1) * 50 <= many.1, "{kind:?}: {one:?} {many:?}");
    }
}
