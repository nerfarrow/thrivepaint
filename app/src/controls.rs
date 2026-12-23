//! What the windows of adjustments and effects are made of: sliders, dials, places in the picture.

use crate::{bars::spin, icons, sheet::Sheet};
use gtk::{gdk, glib, graphene, gsk, prelude::*};
use std::{cell::Cell, rc::Rc};
use thrivepaint_core::Px;

// ---- sliders ----

pub struct Knob {
    pub name: &'static str,
    pub lo: f64,
    pub hi: f64,
    /// Where it starts, and what the button behind it goes back to.
    pub home: f64,
    pub digits: u32,
    /// The colors of its track, by their name in the style sheet.
    pub look: &'static str,
    /// It goes slowly at first and then faster: for what matters most while it is small.
    pub square: bool,
}

pub const fn knob(name: &'static str, lo: f64, hi: f64, home: f64, look: &'static str) -> Knob {
    Knob { name, lo, hi, home, digits: 0, look, square: false }
}

pub struct Slider {
    pub row: gtk::Box,
    pub level: gtk::Adjustment,
    pub number: gtk::SpinButton,
}

/// The number and the way back.
fn number(k: &Knob) -> (gtk::SpinButton, gtk::Button) {
    let number = spin(k.lo, k.hi, k.home, if k.name.is_empty() { "Type a number, or turn the wheel over it" } else { k.name });
    let level = number.adjustment();
    if k.digits > 0 {
        // A hundred steps from one end to the other, or nearly.
        let step = 10f64.powf(((k.hi - k.lo) / 100.0).log10().floor()).clamp(0.1f64.powi(k.digits as i32), 1.0);
        level.set_step_increment(step);
        level.set_page_increment(step * 10.0);
    }
    number.set_digits(k.digits);
    number.set_width_chars(5);
    number.set_activates_default(true);
    let back = icons::button("undo", &format!("Back to {}", k.home), {
        let home = k.home;
        move || level.set_value(home)
    });
    back.add_css_class("back");
    (number, back)
}

/// The slider, the number and the way back.
pub fn slider(k: &Knob) -> Slider {
    slider_of(k, 250)
}

pub fn slider_of(k: &Knob, wide: i32) -> Slider {
    let (number, back) = number(k);
    let level = number.adjustment();
    let line = gtk::Scale::builder().width_request(wide).valign(gtk::Align::Center).build();
    if k.square {
        let (lo, far) = (k.lo, k.hi - k.lo);
        let at = move |v: f64| ((v - lo) / far).max(0.0).sqrt();
        let place = gtk::Adjustment::new(at(level.value()), 0.0, 1.0, 0.01, 0.1, 0.0);
        line.set_adjustment(&place);
        // Either one moves the other, but not back again.
        let moving = Rc::new(Cell::new(false));
        level.connect_value_changed(glib::clone!(#[weak] place, #[strong] moving, move |l| {
            if !moving.replace(true) {
                place.set_value(at(l.value()));
                moving.set(false);
            }
        }));
        let fine = 10f64.powi(k.digits as i32);
        place.connect_value_changed(glib::clone!(#[weak] level, move |p| {
            if !moving.replace(true) {
                level.set_value(((lo + far * p.value().powi(2)) * fine).round() / fine);
                moving.set(false);
            }
        }));
        if k.lo < k.home && k.home < k.hi {
            line.add_mark(at(k.home), gtk::PositionType::Top, None);
        }
    } else {
        line.set_adjustment(&level);
        line.set_round_digits(k.digits as i32);
        if k.lo < k.home && k.home < k.hi {
            line.add_mark(k.home, gtk::PositionType::Top, None);
        }
    }
    line.add_css_class("knob");
    if !k.look.is_empty() {
        line.add_css_class(k.look);
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&line);
    row.append(&number);
    row.append(&back);
    Slider { row, level, number }
}

// ---- dials ----

/// An angle: 0 is right, 90 is up.
pub fn dial(k: &Knob) -> Slider {
    let (number, back) = number(k);
    number.set_valign(gtk::Align::Start);
    back.set_valign(gtk::Align::Start);
    let level = number.adjustment();
    level.set_step_increment(1.0);
    level.set_page_increment(15.0);
    let sheet = Sheet::new(64, 64);
    sheet.add_css_class("face");
    sheet.set_tooltip_text(Some("Drag to turn it. With Shift it goes in steps of 15°."));
    sheet.on_draw({
        let (level, lo, hi) = (level.clone(), k.lo, k.hi);
        move |_, s, w, h| {
            let (x, y, r) = (w / 2.0, h / 2.0, w.min(h) / 2.0 - 2.0);
            let at = |degrees: f64, r: f32| {
                let a = degrees.to_radians();
                (x + r * a.cos() as f32, y - r * a.sin() as f32)
            };
            let round = gsk::PathBuilder::new();
            round.add_circle(&graphene::Point::new(x, y), r);
            let round = round.to_path();
            let whole = hi - lo >= 360.0;
            s.append_fill(&round, gsk::FillRule::Winding, &if whole { rgba(0.08, 0.08, 0.08, 1.0) } else { rgba(0.17, 0.17, 0.17, 1.0) });
            if !whole {
                // Only so far it goes.
                let part = path([(x, y)].into_iter().chain((0..=24).map(|i| at(lo + (hi - lo) * i as f64 / 24.0, r))));
                part.close();
                s.append_fill(&part.to_path(), gsk::FillRule::Winding, &rgba(0.08, 0.08, 0.08, 1.0));
            }
            s.append_stroke(&round, &gsk::Stroke::new(1.2), &rgba(1.0, 1.0, 1.0, 0.35));
            let hand = gsk::Stroke::new(2.0);
            hand.set_line_cap(gsk::LineCap::Round);
            s.append_stroke(&path([(x, y), at(level.value(), r - 3.0)]).to_path(), &hand, &icons::GREEN);
            let hub = gsk::PathBuilder::new();
            hub.add_circle(&graphene::Point::new(x, y), 2.5);
            s.append_fill(&hub.to_path(), gsk::FillRule::Winding, &rgba(0.91, 0.9, 0.88, 1.0));
        }
    });
    level.connect_value_changed(glib::clone!(#[weak] sheet, move |_| sheet.queue_draw()));
    let turn = glib::clone!(#[weak] level, #[weak] sheet, move |g: &gtk::GestureDrag, x: f64, y: f64| {
        let (dx, dy) = (x - sheet.width() as f64 / 2.0, sheet.height() as f64 / 2.0 - y);
        if dx.hypot(dy) < 3.0 {
            return;
        }
        let a = dy.atan2(dx).to_degrees();
        let a = if g.current_event_state().contains(gdk::ModifierType::SHIFT_MASK) { (a / 15.0).round() * 15.0 } else { (a * 100.0).round() / 100.0 };
        level.set_value(a);
    });
    let g = gtk::GestureDrag::new();
    g.connect_drag_begin({
        let turn = turn.clone();
        move |g, x, y| turn(g, x, y)
    });
    g.connect_drag_update(move |g, dx, dy| {
        if let Some((x, y)) = g.start_point() {
            turn(g, x + dx, y + dy);
        }
    });
    sheet.add_controller(g);
    let row = gtk::Box::builder().spacing(8).width_request(380).build();
    let place = gtk::Box::builder().hexpand(true).halign(gtk::Align::Center).build();
    place.append(&sheet);
    row.append(&place);
    row.append(&number);
    row.append(&back);
    Slider { row, level, number }
}

// ---- places ----

/// A place in the picture, from -1 to 1 across and down: on a small picture of it, or by two sliders, which go
/// as `far` either way.
pub fn place(small: (u32, u32, Vec<Px>), home: (f64, f64), far: f64) -> (gtk::Box, [Slider; 2]) {
    let two = [("Across", home.0), ("Down", home.1)].map(|(name, home)| slider_of(&Knob { digits: 2, ..knob(name, -far, far, home, "") }, 150));
    let (w, h, px) = small;
    let map = Sheet::new(w as i32, h as i32);
    map.add_css_class("face");
    map.set_tooltip_text(Some("Drag the cross to where the middle is"));
    map.set_valign(gtk::Align::Center);
    map.set_halign(gtk::Align::Center);
    let levels = [&two[0].level, &two[1].level].map(|l| l.clone());
    map.on_draw({
        let (picture, levels) = (icons::texture(w, h, &px), levels.clone());
        move |_, s, w, h| {
            let all = rect(0.0, 0.0, w, h);
            s.append_color(&rgba(0.6, 0.6, 0.6, 1.0), &all);
            s.append_texture(&picture, &all);
            let (x, y) = ((w as f64 * (1.0 + levels[0].value()) / 2.0) as f32, (h as f64 * (1.0 + levels[1].value()) / 2.0) as f32);
            let cross = |r: f32| {
                let p = path([(x - r, y), (x + r, y)]);
                p.move_to(x, y - r);
                p.line_to(x, y + r);
                p.to_path()
            };
            s.push_clip(&all);
            s.append_stroke(&cross(8.0), &gsk::Stroke::new(4.0), &rgba(0.0, 0.0, 0.0, 0.8));
            s.append_stroke(&cross(7.0), &gsk::Stroke::new(1.6), &rgba(1.0, 1.0, 1.0, 1.0));
            s.pop();
            s.append_border(&gsk::RoundedRect::from_rect(all, 0.0), &[1.0; 4], &[rgba(0.4, 0.4, 0.4, 1.0); 4]);
        }
    });
    for l in &levels {
        l.connect_value_changed(glib::clone!(#[weak] map, move |_| map.queue_draw()));
    }
    let weak = levels.map(|l| l.downgrade());
    on_drag(&map, glib::clone!(#[weak] map, move |x, y, _, _| {
        for (l, v) in weak.iter().zip([x / map.width() as f64, y / map.height() as f64]) {
            if let Some(l) = l.upgrade() {
                l.set_value(((v * 2.0 - 1.0) * 100.0).round() / 100.0);
            }
        }
    }));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let left = gtk::Box::builder().hexpand(true).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    left.append(&map);
    row.append(&left);
    let sliders = column();
    sliders.set_valign(gtk::Align::Center);
    two.iter().for_each(|s| sliders.append(&s.row));
    row.append(&sliders);
    (row, two)
}

// ---- colors ----

/// Shows a color; a click asks for another one, which with `home` may be see-through. That is its name and the color
/// the button behind it goes back to.
pub fn color(tip: &str, start: Px, clear: bool, home: Option<(&str, Px)>, picked: impl Fn(Px) + 'static) -> gtk::Box {
    let now = Rc::new(Cell::new(start));
    let to = |c: Px| rgba(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0);
    let face = Sheet::new(72, 18);
    face.set_can_target(false);
    let c = now.clone();
    face.on_draw(move |_, s, w, h| {
        let all = rect(0.0, 0.0, w, h);
        if c.get()[3] < 255 {
            s.append_color(&rgba(1.0, 1.0, 1.0, 1.0), &all);
            for (i, j) in (0..(w / 6.0).ceil() as i32).flat_map(|i| (0..(h / 6.0).ceil() as i32).map(move |j| (i, j))).filter(|(i, j)| (i + j) % 2 == 1) {
                let (x, y) = (i as f32 * 6.0, j as f32 * 6.0);
                s.append_color(&rgba(0.75, 0.75, 0.75, 1.0), &rect(x, y, (w - x).min(6.0), (h - y).min(6.0)));
            }
        }
        s.append_color(&to(c.get()), &all);
        s.append_border(&gsk::RoundedRect::from_rect(all, 0.0), &[1.0; 4], &[rgba(0.45, 0.45, 0.45, 1.0); 4]);
    });
    let b = gtk::Button::builder().child(&face).tooltip_text(tip).halign(gtk::Align::Start).css_classes(["flat", "tool"]).build();
    let picked = Rc::new(picked);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&b);
    if let Some((name, home)) = home {
        let (now, picked, face) = (now.clone(), picked.clone(), face.downgrade());
        let back = icons::button("undo", &format!("Back to the {name} color"), move || {
            now.set(home);
            face.upgrade().iter().for_each(|f| f.queue_draw());
            picked(home);
        });
        back.add_css_class("back");
        row.append(&back);
    }
    b.connect_clicked(move |b| {
        let win = b.root().and_downcast::<gtk::Window>();
        let (now, picked, b) = (now.clone(), picked.clone(), b.downgrade());
        glib::spawn_future_local(async move {
            let ask = gtk::ColorDialog::builder().title("Pick a color").modal(true).with_alpha(clear).build();
            if let Ok(c) = ask.choose_rgba_future(win.as_ref(), Some(&to(now.get()))).await {
                now.set([c.red(), c.green(), c.blue(), c.alpha()].map(|v| (v * 255.0).round() as u8));
                b.upgrade().and_then(|b| b.child()).iter().for_each(|f| f.queue_draw());
                picked(now.get());
            }
        });
    });
    row
}

// ---- small things ----

pub fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 4)
}

pub fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).halign(gtk::Align::Start).build()
}

/// Ready to type into.
pub fn first(s: &gtk::SpinButton) {
    s.grab_focus();
    s.select_region(0, -1);
}

/// Where no number comes first, the keys start at OK.
pub fn on_ok(win: &gtk::Window) {
    gtk::prelude::GtkWindowExt::set_focus(win, win.default_widget().as_ref());
}

pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> gdk::RGBA {
    gdk::RGBA::new(r, g, b, a)
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> graphene::Rect {
    graphene::Rect::new(x, y, w, h)
}

pub fn path(points: impl IntoIterator<Item = (f32, f32)>) -> gsk::PathBuilder {
    let p = gsk::PathBuilder::new();
    for (i, (x, y)) in points.into_iter().enumerate() {
        if i == 0 { p.move_to(x, y) } else { p.line_to(x, y) }
    }
    p
}

/// Every press and drag on a drawing: where, which button, how many clicks, and whether it has just begun.
pub fn on_drag(w: &Sheet, f: impl Fn(f64, f64, u32, bool) + 'static) {
    let g = gtk::GestureDrag::builder().button(0).build();
    let f = Rc::new(f);
    let f2 = f.clone();
    g.connect_drag_begin(move |g, x, y| f2(x, y, g.current_button(), true));
    g.connect_drag_update(move |g, dx, dy| {
        if let Some((x, y)) = g.start_point() {
            f(x + dx, y + dy, g.current_button(), false);
        }
    });
    w.add_controller(g);
}
