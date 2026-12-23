use super::{clay::{beside, far}, *};
use crate::model::{
    shape::{by_outline, tests::{figure_of, form, mesh}, Kind as Shape, Mesh},
    Looks,
};
use crate::noise::{high, low, scatter};
use std::time::Instant;

const PICTURE: (u32, u32) = (300, 300);

fn front(f: &Figure) -> Front {
    let mut f = f.clone();
    let b = f.px().bounds();
    let d = f.draw((b.w() as u32, b.h() as u32), Detail::Fine, &Stop::default()).unwrap();
    f.show(d).unwrap()
}

/// Seen from above.
fn top(m: &Mesh) -> Figure {
    let mut f = figure_of(m);
    f.show_so(PICTURE, |f| f.look_from(0.0, 90.0, 0.0));
    f
}

fn block() -> Figure {
    top(&form(Shape::Box, [40.0, 40.0, 20.0], 0.0).mesh(false, 0.0).mesh)
}

fn set(kind: Kind, width: f64, strength: f64) -> Set {
    Set { kind, width, strength, within: None }
}

fn stroke(f: &Figure, s: &Set, way: &[Pt]) -> Option<Figure> {
    let fr = Arc::new(front(f));
    let mut b = Sculptor::new(fr.figure().clone(), Some(fr), way[0], s, None)?;
    for p in &way[1..] {
        b.to(*p);
    }
    b.end()
}

/// The narrowest of its triangles: how high it is for how long it is.
fn narrowest(m: &Mesh) -> f64 {
    m.faces.iter().map(|f| f.map(|i| m.points[i as usize])).map(|[a, b, c]| {
        let d = |p: [f64; 3], q: [f64; 3]| (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f64>();
        let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        d(n, [0.0; 3]).sqrt() / d(a, b).max(d(b, c)).max(d(c, a))
    }).fold(1.0, f64::min)
}

#[test]
fn cutting_it_finer_leaves_it_what_it_was() {
    let f = block();
    let was = mesh(&f);
    let mut c = Clay::new(&f.solid, f.faces());
    for p in [[20.0, 20.0, 20.0], [0.0, 0.0, 20.0], [-20.0, 3.0, 1.0]] {
        let on = c.all().find_any(|f| beside(c.corners(*f), p) < 1e-6).unwrap();
        let found = c.reach(on, (p, 3.0));
        c.refine(&found, (p, 3.0), 0.4);
    }
    assert!(c.triangles() > 2000, "{}", c.triangles());
    let (s, bits) = c.done();
    let bits = bits.unwrap();
    for (f, b) in s.faces.iter().zip(&bits) {
        let t = f.solid_corners(&was_solid(&block()), b);
        (0..3).for_each(|k| assert!(far(t[k], s.points[f.p[k] as usize]) < 1e-6));
    }
    let now = mesh(&Figure::new(Arc::new(s), PICTURE, Looks::default()));
    assert!(now.closed());
    assert!((now.volume() - was.volume()).abs() < 1e-2, "{} {}", now.volume(), was.volume());
    assert_eq!(now.bounds(), was.bounds());
    assert!(narrowest(&now) > 0.2, "{}", narrowest(&now));
}

/// A ball of so many triangles round it, and half as many down.
fn ball(r: f64, n: u32) -> Mesh {
    let down = n / 2;
    let mut points = vec![[0.0, 0.0, r], [0.0, 0.0, -r]];
    for j in 1..down {
        for i in 0..n {
            let (a, b) = (std::f64::consts::TAU * i as f64 / n as f64, std::f64::consts::PI * j as f64 / down as f64);
            points.push([r * b.sin() * a.cos(), r * b.sin() * a.sin(), r * b.cos()]);
        }
    }
    let at = |i: u32, j: u32| 2 + (j - 1) * n + i % n;
    let mut faces = vec![];
    for i in 0..n {
        faces.push([0, at(i, 1), at(i + 1, 1)]);
        faces.push([1, at(i + 1, down - 1), at(i, down - 1)]);
        for j in 1..down - 1 {
            faces.push([at(i, j), at(i, j + 1), at(i + 1, j + 1)]);
            faces.push([at(i, j), at(i + 1, j + 1), at(i + 1, j)]);
        }
    }
    Mesh { points, faces, ..Mesh::default() }
}

#[test]
fn what_is_drawn_round_is_cut_finer_round() {
    let finer = |f: &Figure, round: bool| {
        let mut c = Clay::new(&f.solid, f.faces());
        c.round = round;
        let faces: Vec<u32> = c.all().map(|f| f as u32).collect();
        c.refine(&faces, ([0.0; 3], 1000.0), 1.0);
        assert!(c.triangles() > 10_000, "{}", c.triangles());
        c.s.points.clone()
    };
    let around = |p: &P3| dot(*p, *p).sqrt();
    for n in [16, 32, 64] {
        let f = top(&ball(20.0, n));
        let off = |v: Vec<P3>| v.iter().map(|p| (around(p) - 20.0).abs()).fold(0.0, f32::max);
        let (flat, round) = (off(finer(&f, false)), off(finer(&f, true)));
        eprintln!("{n}: {flat} {round}");
        assert!(round < flat / 4.0, "{n}: {flat} {round}");
    }
    // The ends of a rod stay flat, and its rim is as round as the rest of it.
    let n = 24;
    let mut m = Mesh::default();
    for z in [0.0, 10.0] {
        m.points.extend((0..n).map(|i| (std::f64::consts::TAU * i as f64 / n as f64).sin_cos()).map(|(s, c)| [15.0 * c, 15.0 * s, z]));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        m.faces.extend([[i, j, n + j], [i, n + j, n + i]]);
        if i > 0 && j > 0 {
            m.faces.extend([[0, j, i], [n, n + i, n + j]]);
        }
    }
    let rod = top(&m);
    let v = finer(&rod, true);
    let wide = |p: &P3| p[0].hypot(p[1]);
    for p in &v {
        assert!((0.0..=10.0).contains(&p[2]) && wide(p) < 15.02, "{p:?}");
        if (0.01..9.99).contains(&p[2]) {
            // Flat it would be 0.13 off in the middle.
            assert!((wide(p) - 15.0).abs() < 0.08, "{p:?}");
        }
    }
    let sharp = v.iter().filter(|p| p[2] == 10.0).map(wide).fold(0.0, f32::max);
    assert!((sharp - 15.0).abs() < 0.02, "{sharp}");
}

fn was_solid(f: &Figure) -> Arc<Solid> {
    f.solid.clone()
}

trait Corners {
    fn solid_corners(&self, old: &Solid, b: &Bit) -> [P3; 3];
}
impl Corners for super::super::Face {
    /// Where its corners are by what it is a piece of.
    fn solid_corners(&self, old: &Solid, b: &Bit) -> [P3; 3] {
        let t = old.faces[b.of as usize].p.map(|p| old.points[p as usize]);
        b.w.map(|w| std::array::from_fn(|i| (0..3).map(|k| w[k] * t[k][i]).sum()))
    }
}

#[test]
fn every_kind_does_what_it_says() {
    let f = block();
    let was = mesh(&f);
    let way: Vec<Pt> = (0..20).map(|i| pt(110.0 + i as f64 * 4.0, 150.0)).collect();
    // 300 pixels are a little more than the block: 60 of them are about 10 of its 40.
    let up = stroke(&f, &set(Kind::Pull, 60.0, 0.5), &way).unwrap();
    let m = mesh(&up);
    assert!(m.closed() && m.volume() > was.volume() + 50.0, "{} {}", m.volume(), was.volume());
    let (lo, hi) = m.bounds();
    assert_eq!((lo, [hi[0], hi[1]]), (was.bounds().0, [was.bounds().1[0], was.bounds().1[1]]));
    assert!(hi[2] > 21.0 && hi[2] < 27.0, "{hi:?}");
    assert!(narrowest(&m) > 0.05, "{}", narrowest(&m));

    let down = stroke(&f, &set(Kind::Push, 60.0, 0.5), &way).unwrap();
    let m = mesh(&down);
    assert!(m.closed() && m.volume() < was.volume() - 50.0);
    assert_eq!(m.bounds(), was.bounds());

    // At a corner there is something to make round, in the middle of a side there isn't.
    let corner = |f: &Figure| (0..4).map(|i| f.see([if i % 2 == 0 { 20.0 } else { -20.0 }, if i < 2 { 20.0 } else { -20.0 }, 20.0]).0).collect::<Vec<_>>();
    let c = corner(&f)[0];
    let to = c.lerp(pt(150.0, 150.0), 0.05);
    let round = stroke(&f, &set(Kind::Smooth, 60.0, 1.0), &[to, to]).unwrap();
    let m = mesh(&round);
    assert!(m.closed() && m.volume() < was.volume() - 0.2, "{} {}", m.volume(), was.volume());
    let even = mesh(&stroke(&f, &set(Kind::Smooth, 60.0, 1.0), &way).unwrap());
    assert!(even.closed() && (even.volume() - was.volume()).abs() < 1e-2);

    // Held by its corner it goes where the hand goes.
    let pulled = stroke(&f, &set(Kind::Grab, 60.0, 0.5), &[to, pt(150.0, 150.0).lerp(to, 1.3)]).unwrap();
    let m = mesh(&pulled);
    let (lo, hi) = m.bounds();
    assert!(m.closed() && hi[0].max(-lo[0]) > 22.0, "{lo:?} {hi:?}");
    assert!(narrowest(&m) > 0.02, "{}", narrowest(&m));
    // A click with it does nothing, and beside the model there is nothing to do.
    assert!(stroke(&f, &set(Kind::Grab, 60.0, 0.5), &[to]).is_none());
    assert!(stroke(&f, &set(Kind::Pull, 60.0, 0.5), &[pt(1.0, 1.0)]).is_none());
}

#[test]
fn a_thin_wall_is_never_pushed_through() {
    let f = top(&form(Shape::Box, [40.0, 40.0, 1.0], 0.0).mesh(false, 0.0).mesh);
    let mut f = f;
    for _ in 0..6 {
        f = stroke(&f, &set(Kind::Push, 80.0, 1.0), &[pt(150.0, 150.0)]).unwrap();
    }
    let m = mesh(&f);
    assert!(m.closed() && m.volume() > 600.0, "{}", m.volume());
    assert!(m.bounds().0[2] < -3.0, "{:?}", m.bounds());
    // At the same place the upper side is always above the lower one.
    let c = Clay::new(&f.solid, f.faces());
    let mut least = f32::MAX;
    for x in -8..=8 {
        for y in -8..=8 {
            let (x, y) = (x as f32 + 0.137, y as f32 + 0.241);
            let mut at: Vec<(f32, bool)> = c.all().filter_map(|i| {
                let t = c.corners(i);
                let area = (t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0]);
                let part = |p: P3, q: P3| ((q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])) / area;
                let w = [part(t[1], t[2]), part(t[2], t[0]), part(t[0], t[1])];
                (area != 0.0 && w.iter().all(|w| *w >= 0.0)).then(|| ((0..3).map(|k| w[k] * t[k][2]).sum(), area > 0.0))
            }).collect();
            at.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(at.iter().map(|a| a.1).collect::<Vec<_>>(), [false, true], "{x} {y} {at:?}");
            least = least.min(at[1].0 - at[0].0);
        }
    }
    assert!(least > 0.02, "{least}");
    // Pulled at it only gets thicker.
    let f = stroke(&top(&form(Shape::Box, [40.0, 40.0, 1.0], 0.0).mesh(false, 0.0).mesh), &set(Kind::Pull, 80.0, 1.0), &[pt(150.0, 150.0)]).unwrap();
    assert!(mesh(&f).bounds().0[2] == 0.0 && mesh(&f).bounds().1[2] > 2.0);
}

/// How far the points of one are from the other at most.
fn off(a: &Figure, b: &Figure) -> f32 {
    // Of very many some are enough.
    let each = a.faces().len() / 40_000 + 1;
    let near = Near::new(b.faces().map(|f| (b.solid.faces[f].p.map(|p| b.solid.points[p as usize]), [0.0; 3], f as u32)).collect());
    a.solid.faces[a.faces()].par_iter().step_by(each).flat_map_iter(|f| {
        let t = f.p.map(|p| a.solid.points[p as usize]);
        // And some between them.
        (0..10).flat_map(move |i| (0..10 - i).map(move |j| [i as f32 / 9.0, j as f32 / 9.0, (9 - i - j) as f32 / 9.0])).map(move |w| std::array::from_fn(|k| (0..3).map(|j| w[j] * t[j][k]).sum()))
    }).map(|p| near.find(p, None).unwrap().2).reduce(|| 0.0, f32::max)
}

#[test]
fn fewer_triangles_show_the_same() {
    // All that was only cut finer goes back to what it was.
    let f = block();
    let mut c = Clay::new(&f.solid, f.faces());
    let faces: Vec<u32> = c.all().map(|f| f as u32).collect();
    c.refine(&faces, ([0.0; 3], 1000.0), 2.0);
    let fine = finished(&f, c, None);
    assert!(fine.shows().0 > 3000, "{}", fine.shows().0);
    let (plain, gone) = simplify(&fine, 0.001, &Stop::default()).unwrap();
    assert_eq!((plain.shows().0, gone), (12, fine.shows().0 - 12));
    assert!(mesh(&plain).closed() && (mesh(&plain).volume() - mesh(&f).volume()).abs() < 1e-3);
    assert!(simplify(&plain, 0.001, &Stop::default()).is_err());

    // What is round stays as round as was asked for.
    let ball = top(&form(Shape::Sphere, [30.0, 30.0, 30.0], 0.0).mesh(false, 0.0).mesh);
    let mut last = ball.shows().0;
    for within in [0.02, 0.1, 0.5] {
        let (s, _) = simplify(&ball, within, &Stop::default()).unwrap();
        let (n, m) = (s.shows().0, mesh(&s));
        assert!(n < last && m.closed(), "{within}: {n} of {last}");
        let (a, b) = (off(&ball, &s), off(&s, &ball));
        eprintln!("{within}: {n} triangles, {a} {b}, narrowest {}", narrowest(&m));
        assert!(a <= within as f32 * 1.001 && b <= within as f32 * 1.3, "{within}: {a} {b}");
        last = n;
    }

    // Holes stay open: what comes new is as near to what was there as that is to it.
    for (kind, size) in [(Shape::Tube, [30.0, 30.0, 20.0]), (Shape::ScrewHole, [30.0, 30.0, 20.0]), (Shape::RoundedBox, [30.0, 20.0, 10.0]), (Shape::Cone, [30.0, 30.0, 30.0])] {
        let f = top(&form(kind, size, 6.0).mesh(false, 0.0).mesh);
        for within in [0.01, 0.05, 0.3] {
            let Ok((s, gone)) = simplify(&f, within, &Stop::default()) else { continue };
            let (a, b) = (off(&f, &s), off(&s, &f));
            eprintln!("{kind:?} {within}: {} triangles, {gone} gone, {a} {b}", s.shows().0);
            assert!(mesh(&s).closed() && a <= within as f32 * 1.3 && b <= within as f32 * 1.3, "{kind:?} {within}: {a} {b}");
        }
    }
}

/// A plate with a ragged rim and narrow slits into it: long flat edges run past what is small.
#[test]
fn narrow_slits_stay_open() {
    let n = 300;
    let mut px = vec![[0u8; 4]; (n * n) as usize];
    for (x, y) in (0..n).flat_map(|y| (0..n).map(move |x| (x, y))) {
        let (dx, dy) = (x as f32 - 150.0, y as f32 - 150.0);
        let (r, turn) = ((dx * dx + dy * dy).sqrt(), dy.atan2(dx));
        let slit = |i: i32| {
            let h = scatter(i as u64);
            let (at, deep) = (low(h) * 6.28 - 3.14, 1.0 + 25.0 * high(h));
            (turn - at).abs() * r < 0.8 && r > 130.0 - deep
        };
        if r < 130.0 && !(0..40).any(slit) {
            px[(y * n + x) as usize] = [90, 90, 90, 255];
        }
    }
    let f = Figure::new(Arc::new(by_outline(&Raster::from_pixels(n as u32, n as u32, &px), &Stop::default()).unwrap()), PICTURE, Looks::default());
    for within in [0.15, 0.25, 0.5] {
        let (s, _) = simplify(&f, within, &Stop::default()).unwrap();
        let (a, b) = (off(&f, &s), off(&s, &f));
        eprintln!("{within}: {} triangles instead of {}, {a} {b}", s.shows().0, f.shows().0);
        assert!(mesh(&s).closed() && a <= within as f32 * 1.35 && b <= within as f32, "{within}: {a} {b}");
    }
}

#[test]
fn what_is_drawn_under_the_hand_is_what_it_is() {
    for f in [block(), top(&form(Shape::Sphere, [30.0, 30.0, 30.0], 0.0).mesh(false, 0.0).mesh)] {
        for kind in Kind::ALL {
            let s = Set { within: Some(0.3), ..set(kind, 70.0, 0.8) };
            let way: Vec<Pt> = (0..12).map(|i| pt(120.0 + i as f64 * 5.0, 130.0 + i as f64 * 3.0)).collect();
            let Some(now) = stroke(&f, &s, &way) else {
                assert_eq!(kind, Kind::Simplify);
                continue;
            };
            let again = now.draw(PICTURE, Detail::Fine, &Stop::default()).unwrap().pixels();
            let px = now.px().to_pixels();
            let off = px.iter().zip(&again).filter(|(a, b)| (0..4).any(|i| a[i].abs_diff(b[i]) > 40)).count();
            // Along edges there are fewer places looked at.
            assert!(off < 150, "{kind:?}: {off}");
            assert!(now.up_to_date() && !now.done());
        }
    }
}

#[test]
fn a_part_that_does_not_show_stays_as_it_is() {
    // Two blocks that share a side, as two parts.
    let one = form(Shape::Box, [20.0, 20.0, 20.0], 0.0).mesh(false, 0.0).mesh;
    let two = one.moved(&crate::model::shape::Move { to: [0.0, 0.0, 20.0], ..crate::model::shape::Move::NONE });
    let mut m = super::super::Model { unit: "mm", ..Default::default() };
    let look = m.look(Default::default());
    for part in [&one, &two] {
        let first = m.points.len() as u32;
        let start = m.faces.len() as u32;
        m.points.extend(part.points.iter().map(|p| p.map(|v| v as f32)));
        part.faces.iter().for_each(|f| m.face(f.map(|i| i + first), look, Default::default()));
        m.groups.push(super::super::Group { name: "One".into(), faces: start..m.faces.len() as u32 });
    }
    let mut f = Figure::new(Arc::new(Solid::of(m).unwrap()), PICTURE, Looks::default());
    f.choose(Some(0));
    f.show_so(PICTURE, |f| f.look_from(0.0, 90.0, 0.0));
    let up = stroke(&f, &set(Kind::Pull, 80.0, 1.0), &[pt(150.0, 150.0)]).unwrap();
    assert_eq!(up.pose.group, Some(0));
    let mut other = up.clone();
    other.choose(Some(1));
    assert_eq!(mesh(&other).bounds(), ([-10.0, -10.0, 20.0], [10.0, 10.0, 40.0]));
    assert_eq!(mesh(&other).faces.len(), 12);
    assert!(mesh(&up).closed() && mesh(&up).bounds().1[2] > 20.5, "{} {:?}", mesh(&up).closed(), mesh(&up).bounds());
    // With both showing the side they share goes with the hand for both.
    f.choose(None);
    f.show_so(PICTURE, |f| f.look_from(0.0, 0.0, 0.0));
    let at = f.see([0.0, -10.0, 20.0]).0;
    let both = stroke(&f, &set(Kind::Pull, 60.0, 1.0), &[at]).unwrap();
    for i in 0..2 {
        let mut one = both.clone();
        one.choose(Some(i));
        assert!(mesh(&one).closed() && mesh(&one).bounds().0[1] < -10.3, "{i} {:?}", mesh(&one).bounds());
    }
}

#[test]
fn selected_places_only() {
    let f = block();
    let half = Selection::rect(Rect::new(0, 0, 150, 300), Rect::sized(300, 300)).map(Arc::new);
    let b = Sculptor::new(front(&f).figure().clone(), None, pt(150.0, 150.0), &set(Kind::Pull, 100.0, 1.0), half).unwrap();
    let now = b.end().unwrap();
    let m = mesh(&now);
    assert!(m.closed());
    // What stands up at the border may lean over it a little.
    let high = |lo: f64, hi: f64| m.points.iter().filter(|p| (lo..hi).contains(&p[0])).map(|p| p[2]).fold(0.0, f64::max);
    assert!(high(-20.0, 0.0) > 21.0 && high(0.4, 20.1) < 20.01, "{} {}", high(-20.0, 0.0), high(0.4, 20.1));
}

fn painted(f: &Figure, r: Rect, c: crate::Px) -> Figure {
    let fr = front(f);
    let mut work = fr.bare().clone();
    work.edit(r, |_, _, row| row.fill(c));
    Figure::clone(fr.painted(&work).unwrap().figure())
}

fn count(f: &Figure, c: crate::Px) -> usize {
    front(f).bare().to_pixels().iter().filter(|p| **p == c).count()
}

const RED: crate::Px = [255, 0, 0, 255];

#[test]
fn paint_goes_along() {
    let f = painted(&block(), Rect::new(100, 100, 200, 140), RED);
    let n = count(&f, RED);
    assert!(n > 3700, "{n}");
    // Beside it nothing changes about it, however often.
    let mut g = f.clone();
    for i in 0..5 {
        g = stroke(&g, &set(Kind::Pull, 30.0, 0.3), &[pt(110.0 + i as f64 * 15.0, 200.0)]).unwrap();
    }
    assert!(count(&g, RED).abs_diff(n) < 30, "{} {n}", count(&g, RED));
    // Under the brush it goes where the surface goes; seen from above that is nowhere.
    let g = stroke(&f, &set(Kind::Pull, 60.0, 0.5), &[pt(120.0, 120.0), pt(180.0, 120.0)]).unwrap();
    assert!(count(&g, RED).abs_diff(n) < 250, "{} {n}", count(&g, RED));
    // Once there are fewer triangles as well.
    let (g, _) = simplify(&g, 0.2, &Stop::default()).unwrap();
    assert!(count(&g, RED).abs_diff(n) < 400, "{} {n}", count(&g, RED));
    // And if nothing is cut, the very same places hold it.
    let fine = stroke(&f, &set(Kind::Smooth, 100.0, 0.1), &[pt(150.0, 120.0)]).unwrap();
    let again = stroke(&fine, &set(Kind::Smooth, 100.0, 0.01), &[pt(150.0, 120.0)]).unwrap();
    assert_eq!(fine.shows().0, again.shows().0);
    let (a, b) = (fine.paint.as_ref().unwrap(), again.paint.as_ref().unwrap());
    assert!(a.piece_ptrs().eq(b.piece_ptrs()));
}

#[test]
fn colors_of_its_own_become_paint_where_triangles_are_merged() {
    // A plate with a color at every point that changes from side to side.
    let mut m = super::super::Model { unit: "mm", ..Default::default() };
    let look = m.look(Default::default());
    let n = 30u32;
    for y in 0..=n {
        for x in 0..=n {
            m.points.push([x as f32, y as f32, 0.0]);
        }
    }
    let tint = |p: u32| -> crate::Px { [(p % (n + 1) * 8) as u8, (p / (n + 1) * 8) as u8, 60, 255] };
    for y in 0..n {
        for x in 0..n {
            let a = y * (n + 1) + x;
            for f in [[a, a + 1, a + n + 2], [a, a + n + 2, a + n + 1]] {
                m.face(f, look, super::super::More { tint: Some(f.map(tint)), ..Default::default() });
            }
        }
    }
    let mut f = Figure::new(Arc::new(Solid::of(m).unwrap()), PICTURE, Looks::default());
    f.show_so(PICTURE, |f| f.look_from(0.0, 90.0, 0.0));
    let was = front(&f).bare().to_pixels();
    let (g, _) = simplify(&f, 0.01, &Stop::default()).unwrap();
    assert_eq!(g.shows().0, 2);
    let now = front(&g).bare().to_pixels();
    let off = was.iter().zip(&now).filter(|(a, b)| (0..4).any(|i| a[i].abs_diff(b[i]) > 12)).count();
    assert!(off < 700, "{off}");
}

/// The ones that lie beside the source, if they do: what a hand does to them, and how long that takes.
#[test]
fn large_ones() {
    for path in crate::model::tests::mine() {
        let Ok(s) = crate::model::open(std::path::Path::new(&path), &Stop::default()) else { continue };
        let size = (1600, 1200);
        let f = Figure::new(Arc::new(s), size, Looks::default());
        let fr = Arc::new(front(&f));
        let b = fr.bare().bounds();
        let Some(p) = (0..b.h()).flat_map(|y| [(b.w() / 2, (y * 7) % b.h())]).find(|(x, y)| fr.bare().get(*x, *y)[3] > 0) else { continue };
        let p = pt(p.0 as f64, p.1 as f64);
        let name = path.rsplit('/').next().unwrap();
        let (within, t) = (usual(&f), Instant::now());
        if let Ok((s, gone)) = simplify(&f, within, &Stop::default()) {
            let took = t.elapsed();
            let (a, b) = (off(&f, &s), off(&s, &f));
            eprintln!("{name} within {within}: {} triangles instead of {}, {gone} gone, in {took:?}, {a} {b}", s.shows().0, f.shows().0);
        }
        for kind in Kind::ALL {
            let t = Instant::now();
            let mut b = Sculptor::new(fr.figure().clone(), Some(fr.clone()), p, &set(kind, 120.0, 0.6), None).unwrap();
            b.look();
                    let (begun, t) = (t.elapsed(), Instant::now());
            (1..=10).for_each(|i| {
                b.to(p + pt(i as f64 * 9.0, i as f64 * 4.0));
                b.look();
            });
            let (way, t) = (t.elapsed() / 10, Instant::now());
            let done = b.end();
            eprintln!("{name} {} {kind:?}: {begun:?} down, {way:?} each, {:?} up, {}", f.shows().0, t.elapsed(), done.map_or(0, |f| f.shows().0));
        }
    }
}

