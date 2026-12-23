//! The canvas: draws the picture with everything that floats over it, and turns the mouse,
//! the wheel and fingers into what the tools do.

use crate::{app::App, carving, figure, icons, rulers, sheet::Sheet, sight, text, view::View};
use gtk::{gdk, glib, graphene, gsk, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc, sync::Arc};
use thrivepaint_core::{
    editor::{Button, Editor, Tool},
    geom::{pt, Mods, Pt, Rect},
    open::{Hold, Item},
    selection::Selection,
    transform::{Frame, Grip},
};

/// What the hand on the mouse is doing.
#[derive(Clone, Copy, Debug)]
enum Hand {
    Free,
    Tool { button: u32, both: bool, last: Pt },
    Pan { last: Pt },
    ZoomBox { button: u32, start: Pt, now: Pt },
    Pick { button: u32 },
    Pinch { middle: Pt, apart: f64 },
}

/// The dashed line round the selection, cut into short runs so that each is cheap to draw.
struct Ants {
    /// Kept, not just its address: a freed one's address is soon another's.
    of: Arc<Selection>,
    zoom: f64,
    fill: gsk::Path,
    runs: Vec<(graphene::Rect, gsk::Path, f32)>,
}

/// A selection with too many corners to draw as lines, as a picture of what is on screen.
struct Blot {
    of: Arc<Selection>,
    at: (Pt, f64, (f64, f64), f64, bool),
    picture: gdk::Texture,
}

pub struct Canvas {
    pub sheet: Sheet,
    /// The rulers along the top and the left, and the square where they meet.
    pub top: Sheet,
    pub side: Sheet,
    pub corner: Sheet,
    pub across: gtk::Scrollbar,
    pub down: gtk::Scrollbar,
    hand: Cell<Hand>,
    /// Where the pointer is, if it is over the canvas.
    pub pointer: Cell<Option<Pt>>,
    mods: Cell<Mods>,
    space: Cell<bool>,
    phase: Cell<f32>,
    ants: RefCell<Option<Ants>>,
    blot: RefCell<Option<Blot>>,
    /// How far the arrow keys have pushed what the mouse holds, in pixels of the picture.
    pushed: Cell<Pt>,
    fingers: RefCell<Vec<(usize, Pt)>>,
    /// The squares behind see-through parts, as bright as Settings says.
    pub checks: RefCell<gdk::Texture>,
    /// How hard a pen pressed at the last event; nothing for a mouse.
    pen: Cell<Option<f64>>,
    /// The picture scrolls along while drawing goes past the window's edge.
    rolling: RefCell<Option<glib::SourceId>>,
    /// Where the pointer was at the last event of a drag, even outside the window.
    held_at: Cell<Pt>,
    size: Cell<(f64, f64)>,
    setting: Cell<bool>,
}

const REACH: f64 = 9.0;
/// With more corners than this a selection is drawn as a picture, and its line stands still.
const MANY: usize = 20_000;

impl Canvas {
    pub fn new() -> Canvas {
        let sheet = Sheet::new(80, 80);
        sheet.set_hexpand(true);
        sheet.set_vexpand(true);
        sheet.set_focusable(true);
        sheet.set_overflow(gtk::Overflow::Hidden);
        let bar = |o| gtk::Scrollbar::new(o, Some(&gtk::Adjustment::new(0.0, 0.0, 1.0, 10.0, 100.0, 1.0)));
        let ruler = |w, h| {
            let r = Sheet::new(w, h);
            r.set_visible(false);
            r
        };
        Canvas {
            sheet,
            top: ruler(1, rulers::THICK),
            side: ruler(rulers::THICK, 1),
            corner: ruler(rulers::THICK, rulers::THICK),
            across: bar(gtk::Orientation::Horizontal),
            down: bar(gtk::Orientation::Vertical),
            hand: Cell::new(Hand::Free),
            pointer: Cell::new(None),
            mods: Cell::default(),
            space: Cell::new(false),
            phase: Cell::new(0.0),
            ants: RefCell::default(),
            blot: RefCell::default(),
            pushed: Cell::new(pt(0.0, 0.0)),
            fingers: RefCell::default(),
            checks: RefCell::new(checks()),
            pen: Cell::new(None),
            rolling: RefCell::default(),
            held_at: Cell::new(pt(0.0, 0.0)),
            size: Cell::new((80.0, 80.0)),
            setting: Cell::new(false),
        }
    }

    pub fn size(&self) -> (f64, f64) {
        self.size.get()
    }

    pub fn busy(&self) -> bool {
        !matches!(self.hand.get(), Hand::Free)
    }

    pub fn space(&self) -> bool {
        self.space.get()
    }

    /// The drag was called off: the button may go up whenever.
    pub fn let_go(&self) {
        self.hand.set(Hand::Free);
        self.redraw();
    }

    pub fn redraw(&self) {
        self.sheet.queue_draw();
        self.redraw_rulers();
    }

    pub fn redraw_rulers(&self) {
        if self.top.is_visible() {
            self.top.queue_draw();
            self.side.queue_draw();
            self.corner.queue_draw();
        }
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> graphene::Rect {
    graphene::Rect::new(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32)
}

pub fn wire(app: &Rc<App>) {
    let c = &app.canvas;
    let a = app.clone();
    c.sheet.on_draw(move |_, s, w, h| draw(&a, s, w as f64, h as f64));
    for (r, across) in [(&c.top, true), (&c.side, false)] {
        let a = app.clone();
        r.on_draw(move |me, s, w, h| rulers::draw_ruler(me, s, w, h, across, seen(&a, across)));
    }
    let a = app.clone();
    c.corner.on_draw(move |me, s, w, h| rulers::draw_corner(me, s, w, h, a.units.get()));
    let ctl = gtk::EventControllerLegacy::new();
    let a = app.clone();
    ctl.connect_event(move |_, e| event(&a, e));
    c.sheet.add_controller(ctl);
    let gone = gtk::EventControllerMotion::new();
    let a = app.clone();
    gone.connect_leave(move |_| {
        a.canvas.pointer.set(None);
        a.canvas.redraw();
        a.show_place(None);
    });
    c.sheet.add_controller(gone);
    for (bar, across) in [(&c.across, true), (&c.down, false)] {
        let a = app.clone();
        bar.adjustment().connect_value_changed(move |v| {
            if !a.canvas.setting.get() {
                change_view(&a, |view, _, _| {
                    let at = v.value() + v.page_size() / 2.0;
                    if across { view.centre.x = at } else { view.centre.y = at }
                    view.fit = false;
                });
            }
        });
    }
    // The line round the selection walks, but only while someone could see it.
    let a = app.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
        let walks = |p: &Rc<crate::view::Pic>| {
            let e = p.ed.borrow();
            e.doc.selection.as_ref().is_some_and(|s| s.corners() <= MANY) || e.text().is_some()
        };
        if a.win.is_active() && a.pic().as_ref().is_some_and(walks) {
            a.canvas.phase.set((a.canvas.phase.get() + 1.0) % 8.0);
            a.canvas.redraw();
        }
        glib::ControlFlow::Continue
    });
}

/// Changes where the view is, then brings along everything that shows it.
pub fn change_view(app: &Rc<App>, f: impl FnOnce(&mut View, (f64, f64), (f64, f64))) {
    let Some(pic) = app.pic() else { return };
    let mut v = pic.view.get();
    f(&mut v, app.canvas.size(), pic.size());
    if !crate::view::overscroll() && !pic.ed.borrow().of_models() {
        v.keep_in(app.canvas.size(), pic.size());
    }
    pic.view.set(v);
    app.canvas.redraw();
    show_view(app);
}

/// Scrollbars and the zoom slider.
pub fn show_view(app: &Rc<App>) {
    let c = &app.canvas;
    c.setting.set(true);
    let view = app.pic().map(|p| (p.view.get(), p.size()));
    for (bar, across) in [(&c.across, true), (&c.down, false)] {
        let Some((v, doc)) = view else {
            bar.set_opacity(0.0);
            continue;
        };
        let (centre, all, room) = if across { (v.centre.x, doc.0, c.size().0) } else { (v.centre.y, doc.1, c.size().1) };
        let page = room / v.zoom;
        let (lo, hi) = if crate::view::overscroll() { (-page / 2.0, all + page / 2.0) } else { (0.0, all.max(page)) };
        bar.adjustment().configure(centre - page / 2.0, lo, hi, 20.0 / v.zoom, page * 0.9, page);
        bar.set_opacity(if page >= all { 0.0 } else { 1.0 });
        bar.set_sensitive(page < all);
    }
    c.setting.set(false);
    app.bars.show_zoom(view.map(|(v, _)| v));
}

// ---- drawing ----

fn draw(app: &Rc<App>, s: &gtk::Snapshot, w: f64, h: f64) {
    let c = &app.canvas;
    let resized = c.size.replace((w, h)) != (w, h);
    let Some(pic) = app.pic() else { return };
    let doc = pic.size();
    let only_models = pic.ed.borrow().of_models();
    follow(&pic);
    let mut v = pic.view.get();
    let first = pic.fresh.take();
    if first || (resized && v.fit) {
        if first { v.fit_to((w, h), doc, true) } else { v.fit_again((w, h), doc) }
        v.fit = first && v.zoom < 1.0 || v.fit;
    }
    v.centre = pt(v.centre.x.clamp(0.0, doc.0), v.centre.y.clamp(0.0, doc.1));
    if !crate::view::overscroll() && !only_models {
        v.keep_in((w, h), doc);
    }
    pic.view.set(v);
    if first || resized {
        let a = app.clone();
        glib::idle_add_local_once(move || show_view(&a));
    }
    let size = (w, h);
    let o = v.origin(size);
    let z = v.zoom;
    let scale = on_glass(&c.sheet).0;
    // 3D models alone are drawn in a 3D view: the picture is only there to hold them. While something is
    // done to them that only their pixels show, those are drawn, on the window's own background.
    let checks = c.checks.borrow();
    if !(only_models && sight::draw(app, &pic, s, &v, size)) {
        if only_models {
            sight::ground(s, size);
        }
        draw_picture(&c.sheet, s, (!only_models).then_some(&*checks), &v, size, doc, |shows, zoom| {
            let mut ed = pic.ed.borrow_mut();
            let dirty = ed.take_dirty();
            pic.blocks.borrow_mut().look(&ed.doc, dirty, shows, zoom)
        });
    }
    if app.grid.get() {
        rulers::draw_grid(&c.sheet, s, &v, size, doc);
    }
    figure::attend(app, v.zoom * scale);

    let ed = pic.ed.borrow();
    let tool = app.tool.get();
    let to = |p: Pt| pt(o.x + p.x * z, o.y + p.y * z);
    if let Some(sel) = &ed.doc.selection {
        // Not while colors are being judged.
        let filled = (tool.selects() || tool == Tool::MoveSelection) && !app.trying.get();
        if sel.corners() > MANY {
            let t = blot(c, sel, o, z, size, scale, filled);
            s.append_scaled_texture(&t, gsk::ScalingFilter::Nearest, &rect(0.0, 0.0, t.width() as f64 / scale, t.height() as f64 / scale));
        } else {
            draw_selection(c, s, sel, z, o, size, filled);
        }
    }
    if let Some(f) = ed.frame(tool) {
        draw_frame(s, &f, to, ed.doc.selection.is_none());
    }
    if let Some(x) = ed.open().filter(|x| x.item.tool() == tool) {
        draw_open(s, &ed, &x.item, to, REACH / z, c.phase.get());
    }
    if let Hand::ZoomBox { start, now, .. } = c.hand.get() {
        line_box(s, start, now);
    }
    if let (Tool::Sculpt, Some(p)) = (tool, c.pointer.get()) {
        let free = matches!(c.hand.get(), Hand::Free);
        if ed.sculpting() || free && ed.model().is_some() && !carving::turns(app, &ed, pt((p.x - o.x) / z, (p.y - o.y) / z)) {
            ring(s, p, (app.o.borrow().sculpt.width / 2.0 * z) as f32);
        }
    }
    let tip = (app.o.borrow().tip.size / 2.0 * z) as f32;
    if let (true, Some(p)) = (tool.has_tip(), c.pointer.get()) {
        if tip >= 2.0 && !matches!(c.hand.get(), Hand::Pan { .. }) {
            ring(s, p, tip);
        }
    }
    if let (Tool::CloneStamp, Some(from)) = (tool, ed.clone_from) {
        // Where it copies from: it goes along with the mouse once drawing has begun.
        let at = match (from.by, c.pointer.get()) {
            (Some(by), Some(p)) => p + pt(by.0 as f64 * z, by.1 as f64 * z),
            _ => to(from.at),
        };
        ring(s, at, tip.max(3.0));
        for (w, color) in [(3.0, gdk::RGBA::new(0.0, 0.0, 0.0, 0.6)), (1.0, gdk::RGBA::WHITE)] {
            let half = w / 2.0;
            s.append_color(&color, &rect(at.x - 5.0, at.y - half, at.x + 5.0, at.y + half));
            s.append_color(&color, &rect(at.x - half, at.y - 5.0, at.x + half, at.y + 5.0));
        }
    }
}

/// The picture grew round its 3D models (`Document::at`): what the window shows stays where it was.
fn follow(pic: &crate::view::Pic) {
    let at = pic.ed.borrow().doc.at;
    let was = pic.at.replace(at);
    if was != at {
        let mut v = pic.view.get();
        v.centre = v.centre + pt((was.0 - at.0) as f64, (was.1 - at.1) as f64);
        pic.view.set(v);
    }
}

/// What a ruler shows of the picture in the window.
fn seen(app: &App, across: bool) -> Option<rulers::Seen> {
    let pic = app.pic()?;
    let size = app.canvas.size();
    let v = pic.view.get();
    let o = v.origin(size);
    let e = pic.ed.borrow();
    let band = e.doc.selection.as_ref().map(|s| {
        let (a, b) = s.extent();
        if across { (a.x, b.x) } else { (a.y, b.y) }
    });
    let pointer = app.canvas.pointer.get().map(|p| {
        let q = v.to_picture(size, p);
        if across { q.x.floor() } else { q.y.floor() }
    });
    Some(rulers::Seen { start: if across { o.x } else { o.y }, zoom: v.zoom, units: app.units.get(), dpi: e.doc.dpi, band, pointer })
}

/// What shows where nothing is: white and gray.
/// As bright as Settings says: at 1 white and three quarters of it, at 0.75 (the default) 191 and 143.
pub fn checks() -> gdk::Texture {
    let light = crate::settings::now().checks * 255.0;
    let (a, b) = (light as u8, (light * 0.75) as u8);
    let px: Vec<[u8; 4]> = (0..256).map(|i| if (i % 16 < 8) == (i / 16 < 8) { [a, a, a, 255] } else { [b, b, b, 255] }).collect();
    icons::texture(16, 16, &px)
}

/// A picture with the checks under it, as `v` looks at it. `look` has the part of it that shows.
/// Without `checks` nothing is under it, and it casts no shadow.
pub fn draw_picture(sheet: &Sheet, s: &gtk::Snapshot, checks: Option<&gdk::Texture>, v: &View, size: (f64, f64), doc: (f64, f64), look: impl FnOnce(Rect, f64) -> Vec<(Rect, gdk::Texture)>) {
    let (w, h) = size;
    let o = v.origin(size);
    let z = v.zoom;
    // The picture is drawn in the screen's own pixels, which on a scaled screen are finer than
    // the window's. GTK makes a scaled texture in the units it is asked in, so asking in the
    // window's would blur it, and show the edges of the squares it is drawn in.
    let (scale, (ox, oy)) = on_glass(sheet);
    let edge_x = |p: i32| ((o.x + p as f64 * z + ox) * scale).round();
    let edge_y = |p: i32| ((o.y + p as f64 * z + oy) * scale).round();
    let whole = rect(edge_x(0), edge_y(0), edge_x(doc.0 as i32), edge_y(doc.1 as i32));
    let check = (16.0 * scale.round().max(1.0)) as f32;
    s.save();
    s.translate(&graphene::Point::new(-ox as f32, -oy as f32));
    s.scale(1.0 / scale as f32, 1.0 / scale as f32);
    if checks.is_some() && crate::settings::now().shadow {
        s.append_outset_shadow(&gsk::RoundedRect::from_rect(whole, 0.0), &gdk::RGBA::new(0.0, 0.0, 0.0, 0.6), 0.0, 1.0, 1.0, 10.0);
    }
    s.push_clip(&rect(ox * scale, oy * scale, (ox + w) * scale, (oy + h) * scale));
    if let Some(checks) = checks {
        s.push_repeat(&whole, Some(&graphene::Rect::new(whole.x(), whole.y(), check, check)));
        s.append_scaled_texture(checks, gsk::ScalingFilter::Nearest, &graphene::Rect::new(whole.x(), whole.y(), check, check));
        s.pop();
    }
    let filter = if z * scale < 1.0 { gsk::ScalingFilter::Linear } else { gsk::ScalingFilter::Nearest };
    s.push_clip(&whole);
    for (r, t) in look(v.shows(size), z * scale) {
        s.append_scaled_texture(&t, filter, &rect(edge_x(r.x0), edge_y(r.y0), edge_x(r.x1), edge_y(r.y1)));
    }
    s.pop();
    s.pop();
    s.restore();
}

/// The edge of a round brush, seen on light and on dark.
fn ring(s: &gtk::Snapshot, p: Pt, r: f32) {
    for (r, color) in [(r + 1.0, gdk::RGBA::new(0.0, 0.0, 0.0, 0.55)), (r, gdk::RGBA::new(1.0, 1.0, 1.0, 0.9))] {
        let around = graphene::Rect::new(p.x as f32 - r, p.y as f32 - r, r * 2.0, r * 2.0);
        s.append_border(&gsk::RoundedRect::from_rect(around, r), &[1.0; 4], &[color; 4]);
    }
}

/// How many of the screen's pixels one of the window's is, and where the canvas is in the window.
pub fn on_glass(sheet: &Sheet) -> (f64, (f64, f64)) {
    let Some(native) = sheet.native() else { return (1.0, (0.0, 0.0)) };
    let (tx, ty) = native.surface_transform();
    let p = sheet.compute_point(&native, &graphene::Point::zero()).unwrap_or(graphene::Point::zero());
    (native.surface().map_or(1.0, |s| s.scale()), (p.x() as f64 + tx, p.y() as f64 + ty))
}

fn line_box(s: &gtk::Snapshot, a: Pt, b: Pt) {
    let r = rect(a.x.min(b.x).round(), a.y.min(b.y).round(), a.x.max(b.x).round(), a.y.max(b.y).round());
    s.append_border(&gsk::RoundedRect::from_rect(r, 0.0), &[1.0; 4], &[gdk::RGBA::BLACK; 4]);
    s.append_border(&gsk::RoundedRect::from_rect(r.inset_r(1.0, 1.0), 0.0), &[1.0; 4], &[gdk::RGBA::WHITE; 4]);
}

fn draw_selection(c: &Canvas, s: &gtk::Snapshot, sel: &Arc<Selection>, zoom: f64, o: Pt, size: (f64, f64), filled: bool) {
    let mut kept = c.ants.borrow_mut();
    if !kept.as_ref().is_some_and(|a| Arc::ptr_eq(&a.of, sel) && a.zoom == zoom) {
        *kept = Some(ants_of(sel, zoom));
    }
    let a = kept.as_ref().expect("just made");
    s.save();
    s.push_clip(&rect(0.0, 0.0, size.0, size.1));
    s.translate(&graphene::Point::new(o.x as f32, o.y as f32));
    if filled {
        s.append_fill(&a.fill, gsk::FillRule::EvenOdd, &gdk::RGBA::new(0.25, 0.55, 1.0, 0.22));
    }
    s.translate(&graphene::Point::new(0.5, 0.5));
    let see = rect(-o.x, -o.y, size.0 - o.x, size.1 - o.y);
    let under = gsk::Stroke::new(1.0);
    for (around, path, before) in &a.runs {
        if around.intersection(&see).is_none() {
            continue;
        }
        s.append_stroke(path, &under, &gdk::RGBA::WHITE);
        let dash = gsk::Stroke::new(1.0);
        dash.set_dash(&[4.0, 4.0]);
        dash.set_dash_offset((before + 8.0 - c.phase.get()) % 8.0);
        s.append_stroke(path, &dash, &gdk::RGBA::BLACK);
    }
    s.pop();
    s.restore();
}

fn ants_of(sel: &Arc<Selection>, zoom: f64) -> Ants {
    let all = gsk::PathBuilder::new();
    let mut runs = Vec::new();
    for ring in sel.contours() {
        let Some(first) = ring.first() else { continue };
        all.move_to((first.x * zoom) as f32, (first.y * zoom) as f32);
        for p in &ring[1..] {
            all.line_to((p.x * zoom) as f32, (p.y * zoom) as f32);
        }
        all.close();
        // Pieces of at most a hundred pixels each way; level and upright edges stay whole.
        let mut run: Vec<Pt> = vec![pt(first.x * zoom, first.y * zoom)];
        let (mut length, mut before) = (0.0, 0.0);
        let mut close_run = |run: &mut Vec<Pt>, length: f64, before: &mut f64| {
            if run.len() > 1 {
                let b = gsk::PathBuilder::new();
                b.move_to(run[0].x as f32, run[0].y as f32);
                run[1..].iter().for_each(|p| b.line_to(p.x as f32, p.y as f32));
                let (mut lo, mut hi) = (run[0], run[0]);
                for p in run.iter() {
                    lo = pt(lo.x.min(p.x), lo.y.min(p.y));
                    hi = pt(hi.x.max(p.x), hi.y.max(p.y));
                }
                runs.push((rect(lo.x - 1.0, lo.y - 1.0, hi.x + 1.0, hi.y + 1.0), b.to_path(), (*before % 8.0) as f32));
            }
            *before = length;
            let last = *run.last().expect("never empty");
            run.clear();
            run.push(last);
        };
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let (a, b) = (pt(a.x * zoom, a.y * zoom), pt(b.x * zoom, b.y * zoom));
            let straight = a.x == b.x || a.y == b.y;
            let pieces = if straight { 1 } else { (a.dist(b) / 96.0).ceil().clamp(1.0, 4000.0) as i32 };
            if straight && a.dist(b) > 96.0 {
                close_run(&mut run, length, &mut before);
            }
            for k in 1..=pieces {
                let p = a.lerp(b, k as f64 / pieces as f64);
                length += p.dist(*run.last().expect("never empty"));
                run.push(p);
                if straight && a.dist(b) > 96.0 || run[0].dist(p) > 96.0 || run.len() > 200 {
                    close_run(&mut run, length, &mut before);
                }
            }
        }
        close_run(&mut run, length, &mut before);
    }
    Ants { of: sel.clone(), zoom, fill: all.to_path(), runs }
}

const DARK: gdk::RGBA = gdk::RGBA::new(0.05, 0.05, 0.05, 1.0);

fn dot(s: &gtk::Snapshot, p: Pt, r: f32, fill: gdk::RGBA, edge: gdk::RGBA) {
    let around = gsk::RoundedRect::from_rect(graphene::Rect::new(p.x as f32 - r, p.y as f32 - r, r * 2.0, r * 2.0), r);
    s.push_rounded_clip(&around);
    s.append_color(&fill, around.bounds());
    s.pop();
    s.append_border(&around, &[1.5; 4], &[edge; 4]);
}

fn draw_frame(s: &gtk::Snapshot, f: &Frame, at: impl Fn(Pt) -> Pt, line: bool) {
    let corner = |i, j| at(f.nub(i, j));
    if line || f.angle != 0.0 {
        let b = gsk::PathBuilder::new();
        for (n, (i, j)) in [(-1, -1), (1, -1), (1, 1), (-1, 1)].into_iter().enumerate() {
            let p = corner(i, j);
            if n == 0 { b.move_to(p.x as f32, p.y as f32) } else { b.line_to(p.x as f32, p.y as f32) }
        }
        b.close();
        s.append_stroke(&b.to_path(), &gsk::Stroke::new(1.0), &icons::GREEN.with_alpha(0.8));
    }
    for (i, j) in Frame::NUBS {
        dot(s, corner(i, j), 5.0, gdk::RGBA::WHITE, DARK);
    }
    let p = at(f.pivot_at());
    dot(s, p, 6.0, gdk::RGBA::new(0.05, 0.05, 0.05, 0.35), gdk::RGBA::WHITE);
    dot(s, p, 2.0, icons::GREEN, DARK);
}

/// The handles of what was drawn last and can still be changed. `reach` as for `Open::hold`.
fn draw_open(s: &gtk::Snapshot, ed: &Editor, item: &Item, at: impl Fn(Pt) -> Pt, reach: f64, phase: f32) {
    carving::draw(s, item, &at);
    if let Some((a, b)) = item.ends() {
        let (a, b) = (at(a), at(b));
        let path = gsk::PathBuilder::new();
        path.move_to(a.x as f32, a.y as f32);
        path.line_to(b.x as f32, b.y as f32);
        let path = path.to_path();
        s.append_stroke(&path, &gsk::Stroke::new(3.0), &DARK.with_alpha(0.35));
        s.append_stroke(&path, &gsk::Stroke::new(1.0), &gdk::RGBA::WHITE.with_alpha(0.8));
        dot(s, a, 5.0, gdk::RGBA::WHITE, DARK);
        dot(s, b, 5.0, gdk::RGBA::WHITE, DARK);
    }
    if ed.beginning() {
        return;
    }
    if let Some(f) = item.frame() {
        draw_frame(s, f, &at, true);
    }
    let nubs = item.nubs();
    if let (Item::Model(_), [a, _, b, _]) = (item, &nubs[..]) {
        let (a, b) = (at(*a), at(*b));
        s.append_border(&gsk::RoundedRect::from_rect(rect(a.x - 0.5, a.y - 0.5, b.x + 0.5, b.y + 0.5), 0.0), &[1.0; 4], &[icons::GREEN.with_alpha(0.8); 4]);
    }
    // Some can't be pulled at from here.
    for p in nubs.into_iter().filter(|p| p.x.is_finite()) {
        dot(s, at(p), 5.0, gdk::RGBA::WHITE, DARK);
    }
    if let Some(p) = item.origin() {
        dot(s, at(p), 4.0, gdk::RGBA::WHITE, DARK);
    }
    if let Item::Text(t) = item {
        if phase < 4.0 {
            let foot = at(t.at + t.foot);
            let top = at(t.at + t.foot - pt(0.0, t.tall));
            let x = foot.x.round();
            s.append_color(&gdk::RGBA::WHITE.with_alpha(0.85), &rect(x - 1.0, top.y - 1.0, x + 2.0, foot.y + 1.0));
            s.append_color(&gdk::RGBA::BLACK, &rect(x, top.y, x + 1.0, foot.y));
        }
    }
    arrows(s, at(item.handle(reach)));
}

/// The little square with arrows that moves the whole thing.
fn arrows(s: &gtk::Snapshot, p: Pt) {
    let (x, y) = (p.x.round(), p.y.round());
    let r = gsk::RoundedRect::from_rect(rect(x - 9.0, y - 9.0, x + 9.0, y + 9.0), 4.0);
    s.push_rounded_clip(&r);
    s.append_color(&DARK.with_alpha(0.82), r.bounds());
    s.pop();
    s.append_border(&r, &[1.0; 4], &[gdk::RGBA::WHITE.with_alpha(0.9); 4]);
    s.save();
    s.translate(&graphene::Point::new(x as f32, y as f32));
    let b = gsk::PathBuilder::new();
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0f32)] {
        b.move_to(0.0, 0.0);
        b.line_to(dx * 6.0, dy * 6.0);
        b.move_to(dx * 4.0 - dy * 2.0, dy * 4.0 - dx * 2.0);
        b.line_to(dx * 6.0, dy * 6.0);
        b.line_to(dx * 4.0 + dy * 2.0, dy * 4.0 + dx * 2.0);
    }
    s.append_stroke(&b.to_path(), &gsk::Stroke::new(1.3), &icons::GREEN);
    s.restore();
}

/// The selection as it is on screen: tinted inside, dashes along every edge.
fn blot(c: &Canvas, sel: &Arc<Selection>, o: Pt, z: f64, size: (f64, f64), scale: f64, filled: bool) -> gdk::Texture {
    let at = (o, z, size, scale, filled);
    let mut kept = c.blot.borrow_mut();
    if let Some(b) = kept.as_ref().filter(|b| Arc::ptr_eq(&b.of, sel) && b.at == at) {
        return b.picture.clone();
    }
    let (w, h) = ((size.0 * scale).ceil().max(1.0) as usize, (size.1 * scale).ceil().max(1.0) as usize);
    let place = |i: usize, o: f64| (((i as f64 + 0.5) / scale - o) / z).floor() as i32;
    let across: Vec<i32> = (0..w).map(|x| place(x, o.x)).collect();
    let mask = sel.mask();
    let (lo, hi) = (across[0], across[w - 1]);
    let mut line = vec![0u8; (hi - lo + 1) as usize];
    let mut read = |y: i32, out: &mut Vec<bool>| {
        mask.read_row(lo, y, &mut line);
        out.clear();
        out.extend(across.iter().map(|x| line[(x - lo) as usize] >= 128));
    };
    let tint = if filled { [64, 140, 255, 56] } else { [0; 4] };
    let mut px = Vec::with_capacity(w * h);
    let (mut above, mut here, mut row) = (vec![], vec![], i32::MIN);
    read(place(0, o.y) - 1, &mut above);
    for y in 0..h {
        let p = place(y, o.y);
        if p != row {
            read(p, &mut here);
            row = p;
        } else {
            above.clone_from(&here);
        }
        for x in 0..w {
            let on = here[x];
            px.push(if on != above[x] || x > 0 && on != here[x - 1] {
                if (x + y) / 4 % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] }
            } else if on {
                tint
            } else {
                [0; 4]
            });
        }
        above.clone_from(&here);
    }
    let picture = icons::texture(w as u32, h as u32, &px);
    *kept = Some(Blot { of: sel.clone(), at, picture: picture.clone() });
    picture
}

// ---- the mouse ----

fn event(app: &Rc<App>, e: &gdk::Event) -> glib::Propagation {
    use gdk::EventType as E;
    let c = &app.canvas;
    let state = e.modifier_state();
    let m = Mods {
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
    };
    let moved = e.position().and_then(|(x, y)| {
        let native = c.sheet.native()?;
        let (tx, ty) = native.surface_transform();
        let p = native.compute_point(&c.sheet, &graphene::Point::new((x - tx) as f32, (y - ty) as f32))?;
        Some((pt(p.x() as f64, p.y() as f64), pt(p.x() as f64 - x, p.y() as f64 - y)))
    });
    let at = moved.map(|m| m.0);
    match e.event_type() {
        E::ButtonPress => {
            c.sheet.grab_focus();
            c.mods.set(m);
            pressed(app, e.axis(gdk::AxisUse::Pressure));
            if let (Some(p), Some(b)) = (at, e.downcast_ref::<gdk::ButtonEvent>()) {
                press(app, p, b.button(), m);
            }
        }
        E::ButtonRelease => {
            if let Some(b) = e.downcast_ref::<gdk::ButtonEvent>() {
                release(app, b.button());
            }
        }
        E::MotionNotify => {
            c.mods.set(m);
            let Some((p, by)) = moved else { return glib::Propagation::Proceed };
            // Everywhere the mouse has been since the last picture on screen, so that quick
            // strokes stay round.
            let follows = app.tool.get().strokes() || app.tool.get() == Tool::LassoSelect;
            if let (Hand::Tool { .. }, true) = (c.hand.get(), follows) {
                for t in e.history() {
                    // GDK_AXIS_X, GDK_AXIS_Y and GDK_AXIS_PRESSURE.
                    let a = t.axes();
                    pressed(app, t.flags().contains(gdk::AxisFlags::PRESSURE).then_some(a[5]));
                    motion(app, pt(a[1] + by.x, a[2] + by.y), m, false);
                }
            }
            pressed(app, e.axis(gdk::AxisUse::Pressure));
            motion(app, p, m, true);
        }
        E::Scroll => {
            if let Some(s) = e.downcast_ref::<gdk::ScrollEvent>() {
                scroll(app, s, m);
            }
        }
        E::TouchBegin | E::TouchUpdate | E::TouchEnd | E::TouchCancel => {
            if let Some(p) = at {
                finger(app, e.event_type(), sequence(e), p, m);
            }
        }
        _ => return glib::Propagation::Proceed,
    }
    glib::Propagation::Stop
}

/// How hard a pen presses, for what comes next; nothing for a mouse.
fn pressed(app: &Rc<App>, k: Option<f64>) {
    app.canvas.pen.set(k);
    if k.is_some() {
        crate::settings::saw_pen(app);
    }
}

/// The pen's pressure, if it sets how big the tip is.
fn pen(app: &App) -> Option<f64> {
    let on = app.o.borrow().pressure && crate::settings::now().pen && app.tool.get().has_tip();
    app.canvas.pen.get().filter(|_| on)
}

/// Drawing past the edge of the window scrolls the picture along, faster the further out, for as
/// long as the button is held. Never past the picture's edge.
fn roll(app: &Rc<App>) {
    let c = &app.canvas;
    if !crate::settings::now().auto_scroll || c.rolling.borrow().is_some() || !matches!(c.hand.get(), Hand::Tool { .. }) || outside(c).is_none() {
        return;
    }
    let a = app.clone();
    let mut last = std::time::Instant::now();
    let id = glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
        let c = &a.canvas;
        let (Some(by), Hand::Tool { .. }, Some(pic)) = (outside(c), c.hand.get(), a.pic()) else {
            c.rolling.replace(None);
            return glib::ControlFlow::Break;
        };
        let dt = last.elapsed().as_secs_f64().min(0.1);
        last = std::time::Instant::now();
        // Window pixels a second: some at once, more the further out.
        let speed = |d: f64| d.signum() * (150.0 + 15.0 * d.abs()).min(4000.0) * (d != 0.0) as u8 as f64;
        let before = pic.view.get().centre;
        change_view(&a, |v, size, doc| {
            v.pan(speed(by.x) * dt, speed(by.y) * dt, doc);
            v.keep_in(size, doc);
        });
        if pic.view.get().centre != before {
            motion(&a, c.held_at.get(), c.mods.get(), true);
        }
        glib::ControlFlow::Continue
    });
    c.rolling.replace(Some(id));
}

/// How far past the window's edges the pointer is, if it is.
fn outside(c: &Canvas) -> Option<Pt> {
    let p = c.held_at.get();
    let (w, h) = c.size();
    let past = |v: f64, end: f64| if v < 0.0 { v } else if v > end { v - end } else { 0.0 };
    let by = pt(past(p.x, w), past(p.y, h));
    (by.x != 0.0 || by.y != 0.0).then_some(by)
}

fn press(app: &Rc<App>, p: Pt, button: u32, m: Mods) {
    let c = &app.canvas;
    let Some(pic) = app.pic() else { return };
    match c.hand.get() {
        Hand::Free => {}
        Hand::Tool { button: first, last, .. } if first != button => return c.hand.set(Hand::Tool { button: first, both: true, last }),
        _ => return,
    }
    c.pointer.set(Some(p));
    let tool = app.tool.get();
    // In the 3D view the right button moves the view, as in a slicer.
    let pans = button == 3 && tool == Tool::Model && sight::on(app);
    if button == 2 || c.space.get() || tool == Tool::Pan || pans {
        c.hand.set(Hand::Pan { last: p });
    } else if button != 1 && button != 3 {
        return;
    } else if tool == Tool::Zoom {
        c.hand.set(Hand::ZoomBox { button, start: p, now: p });
    } else if tool == Tool::ColorPicker {
        c.hand.set(Hand::Pick { button });
        pick(app, p, button, m);
    } else {
        let v = pic.view.get();
        let at = v.to_picture(c.size(), p);
        let b = if button == 3 { Button::Right } else { Button::Left };
        c.pushed.set(pt(0.0, 0.0));
        // Anywhere but on its handle, a click is about the letters.
        if tool == Tool::Text && text::now(app).is_none_or(|_| pic.ed.borrow().open().and_then(|x| x.hold(at, b, REACH / v.zoom)).is_none()) {
            text::click(app, at);
            return point(app, p, m);
        }
        if tool.on_models() && (figure::asked(app, &pic) || carving::laid(app, at)) {
            return;
        }
        c.held_at.set(p);
        pic.ed.borrow_mut().pen = pen(app);
        pic.ed.borrow_mut().press(tool, &app.o.borrow(), at, b, m, REACH / v.zoom);
        if tool.on_models() {
            // It may have taken hold of another one.
            app.show_settings();
        }
        c.hand.set(Hand::Tool { button, both: false, last: p });
        c.redraw();
    }
    point(app, p, m);
}

fn motion(app: &Rc<App>, p: Pt, m: Mods, last_one: bool) {
    let c = &app.canvas;
    c.pointer.set(Some(p));
    let Some(pic) = app.pic() else { return };
    match c.hand.get() {
        Hand::Tool { button, both, last } => {
            c.held_at.set(p);
            if last_one {
                roll(app);
            }
            if last != p || c.rolling.borrow().is_some() {
                let at = pic.view.get().to_picture(c.size(), p) + c.pushed.get();
                pic.ed.borrow_mut().pen = pen(app);
                pic.ed.borrow_mut().drag(&app.o.borrow(), at, m, both);
                // Before the next place the hand gets to is worked out.
                follow(&pic);
                c.hand.set(Hand::Tool { button, both, last: p });
                if matches!(app.tool.get(), Tool::Solid | Tool::Cut) {
                    carving::follow(app);
                }
            }
        }
        Hand::Pan { last } => {
            c.hand.set(Hand::Pan { last: p });
            change_view(app, |v, _, doc| v.pan(last.x - p.x, last.y - p.y, doc));
        }
        Hand::ZoomBox { button, start, .. } => c.hand.set(Hand::ZoomBox { button, start, now: p }),
        Hand::Pick { button } => pick(app, p, button, m),
        Hand::Free | Hand::Pinch { .. } => {}
    }
    if last_one {
        if c.busy() || app.tool.get().has_tip() || app.tool.get() == Tool::Sculpt {
            c.redraw();
        }
        point(app, p, m);
        app.show_status();
    }
}

fn release(app: &Rc<App>, button: u32) {
    let c = &app.canvas;
    let Some(pic) = app.pic() else { return c.hand.set(Hand::Free) };
    match c.hand.get() {
        Hand::Tool { button: first, last, .. } if first != button => return c.hand.set(Hand::Tool { button: first, both: false, last }),
        Hand::ZoomBox { button: b, .. } | Hand::Pick { button: b } if b != button => return,
        Hand::Tool { .. } => {
            pic.ed.borrow_mut().release(&app.o.borrow());
            c.hand.set(Hand::Free);
            app.changed();
        }
        Hand::ZoomBox { start, now, .. } => {
            c.hand.set(Hand::Free);
            if start.dist(now) < 6.0 {
                change_view(app, |v, size, doc| {
                    let z = v.next(button == 1);
                    v.zoom_at(size, now, z, doc);
                });
            } else {
                zoom_to(app, start, now);
            }
        }
        Hand::Pick { .. } => {
            c.hand.set(Hand::Free);
            app.picked();
        }
        _ => c.hand.set(Hand::Free),
    }
    if let Some(p) = c.pointer.get() {
        point(app, p, c.mods.get());
    }
    app.show_status();
}

/// What is between two places on the canvas fills it.
fn zoom_to(app: &Rc<App>, a: Pt, b: Pt) {
    change_view(app, |v, size, _| {
        let (p, q) = (v.to_picture(size, a), v.to_picture(size, b));
        v.zoom = (size.0 / (p.x - q.x).abs()).min(size.1 / (p.y - q.y).abs()).clamp(0.01, 64.0);
        v.centre = p.mid(q);
        v.fit = false;
    });
}

pub fn zoom_to_selection(app: &Rc<App>) {
    let Some(b) = app.pic().and_then(|p| p.ed.borrow().doc.selection.as_ref().map(|s| s.bounds())) else { return };
    change_view(app, |v, size, _| {
        v.zoom = (size.0 * 0.9 / b.w() as f64).min(size.1 * 0.9 / b.h() as f64).clamp(0.01, 64.0);
        v.centre = pt((b.x0 + b.x1) as f64 / 2.0, (b.y0 + b.y1) as f64 / 2.0);
        v.fit = false;
    });
}

fn pick(app: &Rc<App>, p: Pt, button: u32, m: Mods) {
    let Some(pic) = app.pic() else { return };
    let at = pic.view.get().to_picture(app.canvas.size(), p);
    let found = pic.ed.borrow_mut().pick(at, &app.o.borrow(), m.ctrl);
    if let Some(px) = found {
        app.set_color(button == 1, px);
    }
}

/// So many notches of the wheel farther off.
pub fn zoomed(zoom: f64, notches: f64) -> f64 {
    let z = zoom * 1.25f64.powf(-notches);
    // Passing 100% stops there for a moment.
    if (zoom - 1.0) * (z - 1.0) < 0.0 || (z - 1.0).abs() < 0.02 { 1.0 } else { z }
}

fn scroll(app: &Rc<App>, e: &gdk::ScrollEvent, m: Mods) {
    let (mut dx, mut dy) = match e.direction() {
        gdk::ScrollDirection::Up => (0.0, -1.0),
        gdk::ScrollDirection::Down => (0.0, 1.0),
        gdk::ScrollDirection::Left => (-1.0, 0.0),
        gdk::ScrollDirection::Right => (1.0, 0.0),
        _ => e.deltas(),
    };
    let wheel = e.unit() == gdk::ScrollUnit::Wheel;
    // In the 3D view the wheel zooms, toward what is under the pointer.
    let in_3d = sight::on(app);
    if m.ctrl || in_3d && app.tool.get() == Tool::Model {
        let at = app.canvas.pointer.get().unwrap_or(pt(app.canvas.size().0 / 2.0, app.canvas.size().1 / 2.0));
        let notch = if wheel { dy } else { dy / 40.0 };
        change_view(app, |v, size, doc| {
            if in_3d {
                v.zoom_toward(size, at, zoomed(v.zoom, notch), doc);
            } else {
                v.zoom_at(size, at, zoomed(v.zoom, notch), doc);
            }
        });
    } else {
        if m.shift && dx == 0.0 {
            std::mem::swap(&mut dx, &mut dy);
        }
        let k = if wheel { 72.0 } else { 1.0 };
        change_view(app, |v, _, doc| v.pan(dx * k, dy * k, doc));
    }
    // What is under a held button has moved along.
    if let (Hand::Tool { .. }, Some(p)) = (app.canvas.hand.get(), app.canvas.pointer.get()) {
        let h = app.canvas.hand.get();
        if let Hand::Tool { button, both, .. } = h {
            app.canvas.hand.set(Hand::Tool { button, both, last: pt(f64::MIN, 0.0) });
        }
        motion(app, p, m, true);
    }
}

fn sequence(e: &gdk::Event) -> usize {
    use glib::translate::ToGlibPtr;
    let s = e.event_sequence();
    let p: *const gdk::ffi::GdkEventSequence = s.to_glib_none().0;
    p as usize
}

/// One finger is the left button; two move and zoom.
fn finger(app: &Rc<App>, what: gdk::EventType, id: usize, p: Pt, m: Mods) {
    use gdk::EventType as E;
    let c = &app.canvas;
    let pair = |f: &[(usize, Pt)]| (f[0].1.mid(f[1].1), f[0].1.dist(f[1].1).max(1.0));
    match what {
        E::TouchBegin => {
            c.sheet.grab_focus();
            c.fingers.borrow_mut().push((id, p));
            let now = c.fingers.borrow().clone();
            if now.len() == 1 {
                press(app, p, 1, m);
            } else if now.len() == 2 {
                // The first finger had begun to draw: that wasn't meant.
                if let (Hand::Tool { .. }, Some(pic)) = (c.hand.get(), app.pic()) {
                    pic.ed.borrow_mut().cancel(app.tool.get());
                }
                let (middle, apart) = pair(&now);
                c.hand.set(Hand::Pinch { middle, apart });
                c.redraw();
            }
        }
        E::TouchUpdate => {
            if let Some(f) = c.fingers.borrow_mut().iter_mut().find(|f| f.0 == id) {
                f.1 = p;
            }
            let now = c.fingers.borrow().clone();
            match c.hand.get() {
                Hand::Pinch { middle, apart } if now.len() >= 2 => {
                    let (to, wide) = pair(&now);
                    c.hand.set(Hand::Pinch { middle: to, apart: wide });
                    change_view(app, |v, size, doc| {
                        v.pan(middle.x - to.x, middle.y - to.y, doc);
                        let p = v.to_picture(size, to);
                        v.zoom = (v.zoom * wide / apart).clamp(0.01, 64.0);
                        v.centre = pt(p.x - (to.x - size.0 / 2.0) / v.zoom, p.y - (to.y - size.1 / 2.0) / v.zoom);
                    });
                }
                Hand::Pinch { .. } => {}
                _ => motion(app, p, m, true),
            }
        }
        _ => {
            c.fingers.borrow_mut().retain(|f| f.0 != id);
            if let Hand::Pinch { .. } = c.hand.get() {
                if c.fingers.borrow().is_empty() {
                    c.hand.set(Hand::Free);
                }
            } else {
                release(app, 1);
            }
            c.pointer.set(None);
            c.redraw();
        }
    }
}

/// The arrow keys move what the mouse has hold of, pixel by pixel.
pub fn push(app: &Rc<App>, dx: f64, dy: f64) {
    let c = &app.canvas;
    if let (Hand::Tool { button, both, .. }, Some(p), false) = (c.hand.get(), c.pointer.get(), app.tool.get().strokes()) {
        c.pushed.set(c.pushed.get() + pt(dx, dy));
        c.hand.set(Hand::Tool { button, both, last: pt(f64::MIN, 0.0) });
        motion(app, p, c.mods.get(), true);
    }
}

/// A key that changes what a drag does went down or up.
pub fn keys_changed(app: &Rc<App>, m: Mods, space: bool) {
    let c = &app.canvas;
    let was = (c.mods.replace(m), c.space.replace(space));
    if was == (m, space) {
        return;
    }
    let Some(p) = c.pointer.get() else { return };
    if let Hand::Tool { button, both, .. } = c.hand.get() {
        if !app.tool.get().strokes() {
            c.hand.set(Hand::Tool { button, both, last: pt(f64::MIN, 0.0) });
            motion(app, p, m, true);
        }
    }
    point(app, p, m);
}

/// Puts the mouse arrow and the numbers at the bottom right for a place on the canvas.
fn point(app: &Rc<App>, p: Pt, m: Mods) {
    let c = &app.canvas;
    let Some(pic) = app.pic() else { return c.sheet.set_cursor_from_name(None) };
    let v = pic.view.get();
    let at = v.to_picture(c.size(), p);
    app.show_place(Some((at.x.floor() as i32, at.y.floor() as i32)));
    c.redraw_rulers();
    let tool = app.tool.get();
    let name = match c.hand.get() {
        Hand::Pan { .. } => "grabbing",
        _ if c.space.get() || tool == Tool::Pan => "grab",
        _ if tool == Tool::Zoom => "zoom-in",
        Hand::Tool { .. } if tool.moves() || tool.stays_open() => return,
        _ if tool.moves() => match pic.ed.borrow().frame(tool).map(|f| (f, f.grip(at, REACH / v.zoom))) {
            Some((f, Some(g))) if g != Grip::Move => hand_of(&f, g),
            Some(_) if m.ctrl => "copy",
            Some(_) => "move",
            None => "default",
        },
        _ if carving::laying(app) => "pointer",
        _ if tool == Tool::Sculpt => {
            let (ed, free) = (pic.ed.borrow(), matches!(c.hand.get(), Hand::Free));
            match (ed.sculpting(), free && !carving::turns(app, &ed, at)) {
                (true, _) | (_, true) => "crosshair",
                _ if free => "grab",
                _ => "grabbing",
            }
        }
        _ if tool.stays_open() => {
            let ed = pic.ed.borrow();
            let open = ed.open().filter(|x| x.item.tool() == tool);
            match open.and_then(|x| Some((x.item.frame().copied(), x.hold(at, Button::Left, REACH / v.zoom)?))) {
                Some((Some(f), Hold::Frame(g))) => hand_of(&f, g),
                Some((_, Hold::Nub(i))) if tool == Tool::Model => ["nwse-resize", "nesw-resize"][i % 2],
                Some((_, Hold::Spin)) if !m.ctrl => "grab",
                Some((_, Hold::Nub(_))) => "pointer",
                Some((_, Hold::Turn)) => "alias",
                Some(_) => "move",
                None if tool == Tool::Text => "text",
                None if tool == Tool::Model => "pointer",
                None if tool.on_models() && carving::turns(app, &ed, at) => "grab",
                None => "crosshair",
            }
        }
        _ => "crosshair",
    };
    c.sheet.set_cursor_from_name(Some(name));
}

/// The arrow for a part of a frame.
fn hand_of(f: &Frame, g: Grip) -> &'static str {
    match g {
        Grip::Nub(i, j) => {
            let d = f.nub(i, j) - f.nub(-i, -j);
            match d.y.atan2(d.x).to_degrees().rem_euclid(180.0) {
                a if !(22.5..157.5).contains(&a) => "ew-resize",
                a if a < 67.5 => "nwse-resize",
                a if a < 112.5 => "ns-resize",
                _ => "nesw-resize",
            }
        }
        Grip::Turn => "alias",
        Grip::Pivot => "pointer",
        Grip::Move => "move",
    }
}

/// What is on screen, for pasting into.
pub fn on_screen(app: &Rc<App>) -> Rect {
    app.pic().map_or(Rect::EMPTY, |p| p.view.get().shows(app.canvas.size()))
}
