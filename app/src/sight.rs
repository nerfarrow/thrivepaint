//! The 3D view: a picture of nothing but 3D models shows them drawn for the window's own
//! pixels, on Orca's grey, instead of the picture's pixels made larger. Sharp at any zoom, past the
//! picture's edge, and on the graphics card where there is one, so that turning follows the hand.
//! The picture's own pixels are still drawn beside it: they are what is saved and painted on.

use crate::{app::{later, App}, canvas::on_glass, view::{Pic, View}};
use gtk::{gdk, glib, graphene, gsk, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Arc, time::{Duration, Instant}};
use thrivepaint_core::{effect::Stop, geom::pt, model::{Figure, Screen, Shot}};

/// Behind the models: Orca's 3D view in its dark look (#54545A).
const GROUND: gdk::RGBA = gdk::RGBA::new(84.0 / 255.0, 84.0 / 255.0, 90.0 / 255.0, 1.0);
/// So long after the last change it is drawn as well as it gets.
const REST: Duration = Duration::from_millis(140);

/// A model drawn for the window, and what for.
struct Taken {
    figure: Arc<Figure>,
    screen: Screen,
    from: thrivepaint_core::geom::Pt,
    k: f64,
    size: (u32, u32),
    fine: bool,
    texture: Option<gdk::Texture>,
}

/// What a picture's models look like in the window, layer by layer.
#[derive(Default)]
pub struct Shots {
    taken: Vec<Option<Taken>>,
}

thread_local! {
    static DRAWING: Cell<bool> = const { Cell::new(false) };
    /// What is being drawn finely just now, to be stopped when something else is wanted.
    static FINE: RefCell<Option<(Arc<Figure>, Screen, Arc<Stop>)>> = const { RefCell::new(None) };
}

/// The models the 3D view shows of the picture in the window, if it shows it.
pub fn on(app: &App) -> bool {
    app.pic().is_some_and(|p| p.ed.borrow().seen_models().is_some())
}

/// The window's pixels, as a part of the picture: where its first one is, how many of the picture's
/// each is, and how many there are.
fn screen(app: &App, v: &View) -> Screen {
    let (w, h) = app.canvas.size();
    let (scale, (ox, oy)) = on_glass(&app.canvas.sheet);
    let o = v.origin((w, h));
    let (x0, y0) = ((ox * scale).floor(), (oy * scale).floor());
    let size = ((((w + ox) * scale).ceil() - x0).max(1.0) as u32, (((h + oy) * scale).ceil() - y0).max(1.0) as u32);
    let k = 1.0 / (v.zoom * scale);
    Screen { from: pt((x0 / scale - ox - o.x) / v.zoom, (y0 / scale - oy - o.y) / v.zoom), k, size }
}

/// What is behind the models.
pub fn ground(s: &gtk::Snapshot, (w, h): (f64, f64)) {
    s.append_color(&GROUND, &graphene::Rect::new(0.0, 0.0, w as f32, h as f32));
}

/// Draws the models over Orca's grey, as `v` shows the picture. Says whether it did: if not, the picture
/// is to be drawn as ever.
pub fn draw(app: &Rc<App>, pic: &Pic, s: &gtk::Snapshot, v: &View, (w, h): (f64, f64)) -> bool {
    let Some(models) = pic.ed.borrow().seen_models() else { return false };
    ground(s, (w, h));
    let (scale, (ox, oy)) = on_glass(&app.canvas.sheet);
    let o = v.origin((w, h));
    let now = screen(app, v);
    let at = |p: f64, o: f64, off: f64| (o + p * v.zoom + off) * scale;
    s.save();
    s.translate(&graphene::Point::new(-ox as f32, -oy as f32));
    s.scale(1.0 / scale as f32, 1.0 / scale as f32);
    let shots = pic.shots.borrow();
    for (i, _, opacity) in &models {
        let Some(Some(t)) = shots.taken.get(*i) else { continue };
        let Some(texture) = &t.texture else { continue };
        let (x0, y0) = (at(t.from.x, o.x, ox), at(t.from.y, o.y, oy));
        let (x1, y1) = (at(t.from.x + t.size.0 as f64 * t.k, o.x, ox), at(t.from.y + t.size.1 as f64 * t.k, o.y, oy));
        // Drawn for these very pixels: put exactly on them.
        let (r, filter) = if t.k == now.k { ((x0.round(), y0.round(), x1.round(), y1.round()), gsk::ScalingFilter::Nearest) } else { ((x0, y0, x1, y1), gsk::ScalingFilter::Linear) };
        if *opacity < 1.0 {
            s.push_opacity(*opacity as f64);
        }
        s.append_scaled_texture(texture, filter, &graphene::Rect::new(r.0 as f32, r.1 as f32, (r.2 - r.0) as f32, (r.3 - r.1) as f32));
        if *opacity < 1.0 {
            s.pop();
        }
    }
    s.restore();
    drop(shots);
    attend(app, &models, now);
    true
}

/// What is wanted that isn't drawn yet is seen to beside the window.
fn attend(app: &Rc<App>, models: &[(usize, Arc<Figure>, f32)], now: Screen) {
    FINE.with_borrow(|f| {
        if let Some((figure, screen, stop)) = f {
            if *screen != now || !models.iter().any(|m| m.1.same(figure)) {
                stop.stop();
            }
        }
    });
    if !DRAWING.replace(true) {
        glib::spawn_future_local(work(app.clone()));
    }
}

async fn work(app: Rc<App>) {
    let mut rests: Option<(Arc<Figure>, Screen, Instant)> = None;
    loop {
        let Some(pic) = app.pic() else { break };
        let Some(models) = pic.ed.borrow().seen_models() else { break };
        let now = screen(&app, &pic.view.get());
        // The first that doesn't look as it should: drawn quickly at once, well once it rests.
        let next = models.iter().find_map(|(i, f, _)| {
            let shots = pic.shots.borrow();
            match shots.taken.get(*i).and_then(Option::as_ref) {
                Some(t) if t.figure.same(f) && t.screen == now => (!t.fine).then(|| (*i, f.clone(), false)),
                _ => Some((*i, f.clone(), true)),
            }
        });
        let Some((i, f, quick)) = next else { break };
        if !quick {
            let since = rests.as_ref().filter(|r| r.0.same(&f) && r.1 == now).map_or_else(Instant::now, |r| r.2);
            rests = Some((f.clone(), now, since));
            if since.elapsed() < REST {
                glib::timeout_future(Duration::from_millis(15)).await;
                continue;
            }
        }
        let stop = Arc::new(Stop::default());
        if !quick {
            FINE.set(Some((f.clone(), now, stop.clone())));
        }
        let g = f.clone();
        let shot = later(move || g.shoot(now, quick, &stop)).await;
        FINE.set(None);
        let Ok(Some(Shot { px, from, k, size, fine })) = shot else {
            // Stopped, because something else is wanted by now; or it went wrong, which the picture shows.
            if shot.is_err() {
                break;
            }
            continue;
        };
        let texture = (size.0 > 0 && size.1 > 0).then(|| {
            let bytes = glib::Bytes::from_owned(px.into_flattened());
            gdk::MemoryTexture::new(size.0 as i32, size.1 as i32, gdk::MemoryFormat::R8g8b8a8, &bytes, size.0 as usize * 4).upcast()
        });
        let mut shots = pic.shots.borrow_mut();
        if shots.taken.len() <= i {
            shots.taken.resize_with(i + 1, || None);
        }
        shots.taken[i] = Some(Taken { figure: f, screen: now, from, k, size, fine, texture });
        drop(shots);
        app.canvas.sheet.queue_draw();
    }
    DRAWING.set(false);
}
