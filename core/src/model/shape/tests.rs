use super::{whole::whole, work::{gather, size, Done}, *};
use crate::{
    effect::Stop,
    geom::pt,
    model::{open, tests::mine, Figure, Looks, Model, More, Solid},
    Px,
};
use std::{path::Path, sync::Arc};

const RED: Px = [255, 0, 0, 255];
const PICTURE: (u32, u32) = (300, 300);

/// The program with Manifold in it, which the rest here is nothing without.
pub(in crate::model) fn there() -> bool {
    let there = ask::triangles(&[vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]], &Stop::default());
    if there.as_ref().is_err_and(|e| e.contains("isn't installed")) {
        eprintln!("join-solids isn't built");
        return false;
    }
    assert_eq!(there.unwrap().len(), 1);
    true
}

pub(in crate::model) fn figure_of(m: &Mesh) -> Figure {
    let mut model = Model { points: m.points.iter().map(|p| p.map(|v| v as f32)).collect(), unit: "mm", ..Model::default() };
    let look = model.look(Default::default());
    m.faces.iter().for_each(|f| model.face(*f, look, More::default()));
    Figure::new(Arc::new(Solid::of(model).unwrap()), PICTURE, Looks::default())
}

pub(in crate::model) fn form(kind: Kind, size: D3, extra: f64) -> Form {
    Form { kind, size, extra, body: None }
}

/// A block of 40 by 30 by 20, its middle over 0, standing at 0.
fn block() -> Figure {
    figure_of(&form(Kind::Box, [40.0, 30.0, 20.0], 0.0).mesh(false, 0.0).mesh)
}

pub(in crate::model) fn mesh(f: &Figure) -> Mesh {
    gather(&f.solid, f.faces()).0
}

fn run(f: &Figure, op: Op) -> Result<Done, String> {
    Work { op, to: Arc::new(f.clone()) }.run(PICTURE, &Stop::default())
}

pub(super) fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

fn onto(at: D3) -> Move {
    Move { to: at, ..Move::NONE }
}

#[test]
fn every_shape_is_closed_and_has_its_size() {
    for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Model) {
        for (size, extra) in [([10.0, 10.0, 8.0], 2.0), ([10.0, 4.0, 30.0], 0.0), ([3.0, 9.0, 1.0], 14.0)] {
            for into in [false, true] {
                for below in [0.0, 1.5] {
                    let m = form(kind, size, extra).mesh(into, below).mesh;
                    assert!(m.closed(), "{kind:?} {size:?} {extra} {into} {below}");
                    let w = whole(m.clone(), (0..m.faces.len() as u32).collect());
                    assert!(w.mended.nothing() && m.volume() > 0.0, "{kind:?} {size:?} {extra} {into} {below}: {:?}", w.mended);
                    let (lo, hi) = m.bounds();
                    if kind == Kind::Sphere {
                        assert!(near(hi[2] - lo[2], size[2], 1e-9));
                    } else if into {
                        assert!(near(lo[2], -size[2], 1e-9) && near(hi[2], below, 1e-9));
                    } else {
                        assert!(near(hi[2], size[2], 1e-9) && near(lo[2], -below, 1e-9));
                    }
                    if !matches!(kind, Kind::ScrewHole | Kind::Cone) {
                        assert!(near(hi[0] - lo[0], size[0], 0.02) && near(hi[1] - lo[1], size[1], size[1] * 0.2), "{kind:?} {lo:?} {hi:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn turning_is_turning() {
    let m = Move::turn([0.0, 0.0, 1.0], 90.0);
    assert_eq!(m.at([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    let m = Move::turn([1.0, 1.0, 0.0], 37.0).around([3.0, 4.0, 5.0]);
    let p = m.at([3.0, 4.0, 5.0]);
    assert!((0..3).all(|i| near(p[i], [3.0, 4.0, 5.0][i], 1e-12)) && near(m.volume(), 1.0, 1e-12));
    let s = Move::scale([2.0, 1.0, 1.0]);
    // A slope of 45 degrees that gets twice as long faces more upwards.
    let n = s.facing(unit([1.0, 0.0, 1.0]));
    assert!(near(n[2] / n[0], 2.0, 1e-12));
    assert!(Move::scale([-1.0, 1.0, 1.0]).mirrors());
    let n = Move::scale([-1.0, 1.0, 1.0]).facing([1.0, 0.0, 0.0]);
    assert!(near(n[0], -1.0, 1e-12), "{n:?}");
}

#[test]
fn holes_posts_and_what_is_in_both() {
    if !there() {
        return;
    }
    let b = block();
    let post = form(Kind::Box, [10.0, 10.0, 5.0], 0.0);
    let put = |how, below| run(&b, Op::Put { form: post.clone(), at: onto([0.0, 0.0, 20.0]), how, below, ink: Ink::One(Some(RED)), own: false, on: 0 });
    let all = 40.0 * 30.0 * 20.0;
    for (how, volume, faces) in [(How::Join, all + 500.0, 5), (How::CutOut, all - 500.0, 5)] {
        let d = put(how, 0.001).unwrap();
        let m = mesh(&d.figure);
        assert!(m.closed() && near(m.volume(), volume, 0.2), "{how:?} {}", m.volume());
        assert!(d.words.is_none());
        // What is new is red and the rest isn't.
        let s = &d.figure.solid;
        let red: Vec<[D3; 3]> = s.faces.iter().filter(|f| s.looks[f.look as usize].color == Some(RED)).map(|f| f.p.map(|i| wide(s.points[i as usize]))).collect();
        assert!(red.len() >= faces && red.len() < s.faces.len());
        assert!(red.iter().flatten().all(|p| p[0].abs() < 5.001 && p[1].abs() < 5.001));
    }
    let d = run(&b, Op::Put { form: form(Kind::Box, [10.0, 10.0, 5.0], 0.0), at: onto([20.0, 0.0, 15.0]), how: How::Common, below: 0.0, ink: Ink::Around(None), own: false, on: 0 }).unwrap();
    assert!(near(mesh(&d.figure).volume(), 5.0 * 10.0 * 5.0, 0.01));
    // Nowhere near it, and all of it.
    assert!(run(&b, Op::Put { form: post.clone(), at: onto([100.0, 0.0, 0.0]), how: How::CutOut, below: 0.0, ink: Ink::Around(None), own: false, on: 0 }).is_err());
    assert!(run(&b, Op::Put { form: form(Kind::Box, [100.0; 3], 0.0), at: onto([0.0, 0.0, 50.0]), how: How::CutOut, below: 0.0, ink: Ink::Around(None), own: false, on: 0 }).is_err());
}

#[test]
fn a_cut_leaves_two_closed_parts() {
    if !there() {
        return;
    }
    let b = block();
    let n = unit([1.0, 0.2, 2.0]);
    let d = run(&b, Op::Cut { n, d: dot(n, [1.0, 2.0, 9.0]), keep: Side::Both, apart: 7.0, ink: Ink::Around(None) }).unwrap().figure;
    assert_eq!(d.solid.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Lower Part", "Upper Part"]);
    let halves = [0, 1].map(|g| {
        let mut f = d.clone();
        f.choose(Some(g));
        mesh(&f)
    });
    assert!(halves.iter().all(|m| m.closed()));
    assert!(near(halves[0].volume() + halves[1].volume(), 24000.0, 0.5));
    let least = |m: &Mesh| m.points.iter().map(|p| dot(n, *p)).fold(f64::MAX, f64::min);
    assert!(near(least(&halves[1]) - dot(n, [1.0, 2.0, 9.0]), 7.0, 1e-4));
    let upper = run(&b, Op::Cut { n, d: dot(n, [1.0, 2.0, 9.0]), keep: Side::Upper, apart: 7.0, ink: Ink::Around(None) }).unwrap().figure;
    assert!(upper.solid.groups.is_empty() && near(mesh(&upper).volume(), halves[1].volume(), 0.01));
    assert!(run(&b, Op::Cut { n: [0.0, 0.0, 1.0], d: 21.0, keep: Side::Both, apart: 0.0, ink: Ink::Around(None) }).is_err());
    // And together again.
    let one = run(&d, Op::Melt);
    assert!(one.is_ok_and(|o| near(mesh(&o.figure).volume(), 24000.0, 0.5)), "they are apart, so all of both is there");
}

#[test]
fn sizes_sides_and_turns() {
    let b = block();
    let m = run(&b, Op::Move(Move::scale([2.0, 1.0, 0.5]).standing(&b))).unwrap().figure;
    let s = size(&m);
    assert!(near(s[0], 80.0, 1e-4) && near(s[1], 30.0, 1e-4) && near(s[2], 10.0, 1e-4));
    let (lo, _) = work::bounds(&m);
    assert!(near(lo[2], 0.0, 1e-5) && near(mesh(&m).volume(), 24000.0, 0.1));
    for m in [Move::scale([-1.0, 1.0, 1.0]), Move::turn([1.0, 0.0, 0.0], 90.0), Move::turn([1.0, 2.0, 3.0], 33.0)] {
        let f = run(&b, Op::Move(m.standing(&b))).unwrap().figure;
        let g = mesh(&f);
        assert!(g.closed() && near(g.volume(), 24000.0, 0.1), "{m:?}: {}", g.volume());
        assert!(near(work::bounds(&f).0[2], 0.0, 1e-4));
        // The corners face where the faces do.
        let s = &f.solid;
        for (i, t) in s.faces.iter().enumerate() {
            let [a, b, c] = t.p.map(|i| wide(s.points[i as usize]));
            let n = unit(cross(sub(b, a), sub(c, a)));
            assert!(s.corners[i].iter().all(|k| dot(n, k.map(|v| v as f64 / 32767.0)) > 0.99));
        }
    }
}

#[test]
fn what_is_broken_is_mended() {
    let b = mesh(&block());
    // Without one triangle, one the wrong way round, one twice.
    let mut m = b.clone();
    m.faces.remove(3);
    m.faces[0].swap(1, 2);
    m.faces.push(m.faces[5]);
    let d = run(&figure_of(&m), Op::Repair).unwrap();
    let w = mesh(&d.figure);
    assert!(w.closed() && near(w.volume(), 24000.0, 0.1));
    assert_eq!(d.words.unwrap(), "1 hole was closed, 1 triangle was turned outwards, 1 useless triangle was left out.");
    assert!(run(&block(), Op::Repair).is_err());
    // Inside out altogether.
    let mut m = b.clone();
    m.faces.iter_mut().for_each(|f| f.swap(0, 1));
    assert!(near(mesh(&run(&figure_of(&m), Op::Repair).unwrap().figure).volume(), 24000.0, 0.1));
}

#[test]
fn parts_come_apart_with_their_hollows() {
    // A hollow block, and a smaller one beside it.
    let (a, inner, c) = (form(Kind::Box, [20.0; 3], 0.0), form(Kind::Box, [10.0; 3], 0.0), form(Kind::Box, [5.0; 3], 0.0));
    let mut m = a.mesh(false, 0.0).mesh;
    let mut add = |o: Mesh, inside: bool| {
        let n = m.points.len() as u32;
        m.points.extend(o.points);
        m.faces.extend(o.faces.iter().map(|f| f.map(|i| i + n)).map(|f| if inside { [f[0], f[2], f[1]] } else { f }));
    };
    add(inner.mesh(false, 0.0).mesh.moved(&onto([0.0, 0.0, 5.0])), true);
    add(c.mesh(false, 0.0).mesh.moved(&onto([30.0, 0.0, 0.0])), false);
    let f = figure_of(&m);
    let d = run(&f, Op::Split).unwrap().figure;
    let sizes: Vec<f64> = (0..d.solid.groups.len()).map(|g| {
        let mut one = d.clone();
        one.choose(Some(g));
        mesh(&one).volume()
    }).collect();
    assert!(sizes.len() == 2 && near(sizes[0], 7000.0, 0.1) && near(sizes[1], 125.0, 0.01), "{sizes:?}");
    assert!(run(&block(), Op::Split).is_err());
    let mut one = d.clone();
    one.choose(Some(0));
    let left = run(&one, Op::Drop).unwrap().figure;
    assert!(near(mesh(&left).volume(), 125.0, 0.01));
    assert!(run(&block(), Op::Drop).is_err());
    if there() {
        let d = run(&d, Op::Melt).unwrap().figure;
        assert!(d.solid.groups.is_empty() && near(mesh(&d).volume(), 7125.0, 0.1));
    }
}

/// Models as they come from everywhere, where there are some: nothing is lost and nothing is added.
#[test]
fn real_ones_stay_whole() {
    if !there() {
        return;
    }
    for path in mine() {
        let Ok(s) = open(Path::new(&path), &Stop::default()) else { continue };
        let f = Figure::new(Arc::new(s), (1600, 1200), Looks::default());
        let n = f.solid.triangles();
        let start = std::time::Instant::now();
        let (g, from) = gather(&f.solid, 0..n);
        let w = whole(g, from);
        let mended = start.elapsed().as_millis();
        let all = w.mesh.volume();
        let (lo, hi) = w.mesh.bounds();
        let middle: D3 = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
        let wide = (0..3).map(|i| hi[i] - lo[i]).fold(0.0, f64::max);
        let mut line = format!("{path}: {n} triangles, {:?}, closed {}, mended in {mended} ms", w.mended, w.mesh.closed());
        let vol = |r: &Result<Done, String>| r.as_ref().map(|d| {
            let g = gather(&d.figure.solid, 0..d.figure.solid.triangles()).0;
            (g.volume(), g.closed())
        }).map_err(|e| e.clone());
        for (name, op) in [
            ("cut", Op::Cut { n: unit([0.3, 0.2, 1.0]), d: dot(unit([0.3, 0.2, 1.0]), middle), keep: Side::Both, apart: 0.0, ink: Ink::Around(None) }),
            ("hole", Op::Put { form: form(Kind::Cylinder, [wide / 4.0, wide / 4.0, wide * 2.0], 0.0), at: onto([middle[0], middle[1], middle[2] + wide]), how: How::CutOut, below: 0.0, ink: Ink::Around(None), own: false, on: 0 }),
            ("in it", Op::Put { form: form(Kind::Cylinder, [wide / 4.0, wide / 4.0, wide * 2.0], 0.0), at: onto([middle[0], middle[1], middle[2] - wide]), how: How::Common, below: 0.0, ink: Ink::Around(None), own: false, on: 0 }),
        ] {
            let start = std::time::Instant::now();
            let r = run(&f, op);
            line += &format!("\n    {name}: {:?} of {all:.1} in {} ms", vol(&r), start.elapsed().as_millis());
        }
        println!("{line}");
    }
    let _ = pt(0.0, 0.0);
}
