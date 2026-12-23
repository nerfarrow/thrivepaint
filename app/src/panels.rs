//! The four windows that float over the canvas: Tools, History, Layers and Colors. They are
//! part of the main window, because on Wayland a program can't say where its windows go.

use crate::{app::App, icons};
use gtk::{gdk, graphene, prelude::*};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub right: bool,
    pub bottom: bool,
    /// From that corner.
    pub x: i32,
    pub y: i32,
    /// How tall, for the ones with a list in them.
    pub h: i32,
    pub shown: bool,
}

pub struct Panel {
    pub name: &'static str,
    pub frame: gtk::Box,
    pub body: gtk::Box,
    title: gtk::Box,
    close: gtk::Button,
    grip: Option<gtk::Box>,
    pub place: Cell<Place>,
    home: Place,
    /// The pointer is over it.
    over: Cell<bool>,
}

impl Panel {
    pub fn new(name: &'static str, right: bool, bottom: bool, h: i32) -> Panel {
        let home = Place { right, bottom, x: 10, y: 10, h, shown: true };
        let frame = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["panel"]).overflow(gtk::Overflow::Hidden).build();
        let title = gtk::Box::builder().css_classes(["panel-title"]).build();
        title.append(&gtk::Label::builder().label(name).halign(gtk::Align::Start).hexpand(true).build());
        let close = gtk::Button::builder().child(&icons::icon("close", 12)).css_classes(["flat", "panel-close"]).focus_on_click(false).build();
        title.append(&close);
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).vexpand(true).css_classes(["panel-body"]).build();
        frame.append(&title);
        frame.append(&body);
        let grip = (h > 0).then(|| gtk::Box::builder().css_classes(["panel-grip"]).height_request(6).build());
        if let Some(g) = &grip {
            g.set_cursor_from_name(Some("ns-resize"));
            frame.append(g);
        }
        Panel { name, frame, body, title, close, grip, place: Cell::new(home), home, over: Cell::new(false) }
    }

    pub fn show(&self, on: bool) {
        self.place.set(Place { shown: on, ..self.place.get() });
        self.frame.set_visible(on);
    }

    /// See-through while the pointer is away, if so set.
    pub fn fade(&self) {
        if crate::settings::now().translucent && !self.over.get() {
            self.frame.add_css_class("faded");
        } else {
            self.frame.remove_css_class("faded");
        }
    }

    pub fn reset(&self) {
        self.place.set(self.home);
        self.frame.set_visible(true);
    }

    /// Where it goes in a window this big: never off the edge.
    fn spot(&self, w: i32, h: i32) -> gdk::Rectangle {
        let p = self.place.get();
        let wide = self.frame.measure(gtk::Orientation::Horizontal, -1).1;
        let least = self.frame.measure(gtk::Orientation::Vertical, wide).0;
        let tall = if p.h > 0 { p.h.clamp(least, (h - 8).max(least)) } else { self.frame.measure(gtk::Orientation::Vertical, wide).1 };
        let one = |far: bool, off: i32, size: i32, room: i32| (if far { room - size - off } else { off }).clamp(0, (room - size).max(0));
        gdk::Rectangle::new(one(p.right, p.x, wide, w), one(p.bottom, p.y, tall, h), wide, tall)
    }
}

pub fn wire(app: &Rc<App>) {
    let a = app.clone();
    app.over.connect_get_child_position(move |o, w| a.panels().iter().find(|p| p.frame == *w).map(|p| p.spot(o.width(), o.height())));
    for (i, p) in app.panels().into_iter().enumerate() {
        app.over.add_overlay(&p.frame);
        let a = app.clone();
        p.close.connect_clicked(move |_| a.show_panel(i, false));
        let near = gtk::EventControllerMotion::new();
        let a = app.clone();
        near.connect_enter(move |_, _, _| {
            a.panels()[i].over.set(true);
            a.panels()[i].fade();
        });
        let a = app.clone();
        near.connect_leave(move |_| {
            a.panels()[i].over.set(false);
            a.panels()[i].fade();
        });
        p.frame.add_controller(near);

        // Dragged by its title; afterwards it keeps to the corner it is nearest to.
        let drag = gtk::GestureDrag::new();
        let from = Rc::new(Cell::new((0.0f32, 0.0f32, 0i32, 0i32)));
        let spot = move |a: &Rc<App>, g: &gtk::GestureDrag, dx: f64, dy: f64| {
            let (x, y) = g.start_point().unwrap_or_default();
            g.widget().and_then(|w| w.compute_point(&a.over, &graphene::Point::new((x + dx) as f32, (y + dy) as f32)))
        };
        let (a, f) = (app.clone(), from.clone());
        drag.connect_drag_begin(move |g, _, _| {
            if let Some(p) = spot(&a, g, 0.0, 0.0) {
                let r = a.panels()[i].spot(a.over.width(), a.over.height());
                f.set((p.x(), p.y(), r.x(), r.y()));
            }
        });
        let (a, f) = (app.clone(), from.clone());
        drag.connect_drag_update(move |g, dx, dy| {
            let Some(p) = spot(&a, g, dx, dy) else { return };
            let (x0, y0, x, y) = f.get();
            let panel = a.panels()[i];
            let r = panel.spot(a.over.width(), a.over.height());
            let (w, h) = (a.over.width() - r.width(), a.over.height() - r.height());
            let x = (x + (p.x() - x0) as i32).clamp(0, w.max(0));
            let y = (y + (p.y() - y0) as i32).clamp(0, h.max(0));
            let (right, bottom) = (x > w / 2, y > h / 2);
            panel.place.set(Place { right, bottom, x: if right { w - x } else { x }, y: if bottom { h - y } else { y }, ..panel.place.get() });
            a.over.queue_allocate();
        });
        p.title.add_controller(drag);

        if let Some(grip) = &p.grip {
            let drag = gtk::GestureDrag::new();
            let (a, f) = (app.clone(), from.clone());
            drag.connect_drag_begin(move |g, _, _| {
                if let Some(q) = spot(&a, g, 0.0, 0.0) {
                    f.set((q.x(), q.y(), a.panels()[i].frame.height(), 0));
                }
            });
            let a = app.clone();
            drag.connect_drag_update(move |g, dx, dy| {
                let Some(q) = spot(&a, g, dx, dy) else { return };
                let (_, y0, h, _) = from.get();
                let panel = a.panels()[i];
                let was = panel.place.get();
                let tall = (h + (q.y() - y0) as i32).clamp(120, a.over.height().max(120));
                // The top stays where it is.
                let y = if was.bottom { (was.y - (tall - panel.frame.height())).max(0) } else { was.y };
                panel.place.set(Place { h: tall, y, ..was });
                a.over.queue_allocate();
            });
            grip.add_controller(drag);
        }
    }
}
