//! Trying out settings on the picture. The work is done beside the window, so that a slider never
//! waits for a big picture: what it passed in the meantime is skipped, and what takes long is
//! dropped for what is wanted now.

use crate::{app::{App, later}, dialogs::dialog, figure, view::Pic};
use gtk::{glib, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc, sync::Arc, time::{Duration, Instant}};
use thrivepaint_core::{adjust::{Adjust, Subject}, effect::{Effect, Stop}, raster::Raster};

/// So long something may still take when already something else is wanted: often enough it shows the way there.
const PATIENCE: Duration = Duration::from_millis(400);
/// After so long the window says that it is working.
const SLOW: Duration = Duration::from_millis(300);

#[derive(Clone, PartialEq)]
pub enum Change {
    Adjust(Adjust),
    Effect(Effect),
}

impl From<Adjust> for Change {
    fn from(a: Adjust) -> Change {
        Change::Adjust(a)
    }
}

impl From<Effect> for Change {
    fn from(e: Effect) -> Change {
        Change::Effect(e)
    }
}

impl Change {
    fn name(&self) -> &'static str {
        match self {
            Change::Adjust(a) => a.name(),
            Change::Effect(e) => e.name(),
        }
    }

    fn nothing(&self) -> bool {
        match self {
            Change::Adjust(a) => a.nothing(),
            Change::Effect(e) => e.nothing(),
        }
    }

    fn make(&self, s: &Subject, stop: &Stop) -> Option<Raster> {
        match self {
            Change::Adjust(a) => Some(s.with(a)),
            Change::Effect(e) => s.affected(e, stop),
        }
    }
}

pub struct Trial {
    app: Rc<App>,
    /// The picture and the layer as it was. Gone once it is over.
    on: RefCell<Option<(Rc<Pic>, Arc<Subject>)>>,
    want: RefCell<Option<Change>>,
    shown: RefCell<Option<(Change, Raster)>>,
    busy: Cell<bool>,
    /// What is being worked on: since when, and how to stop it.
    job: RefCell<Option<(Instant, Arc<Stop>)>>,
    /// OK was pressed: it ends as soon as what is wanted is there.
    ending: Cell<bool>,
    /// An adjustment, which changes the colors of a 3D model. What an effect makes of one is a picture.
    colors: bool,
    win: glib::WeakRef<gtk::Window>,
    note: gtk::Label,
}

impl Trial {
    pub fn adjustment(app: &Rc<App>) -> Option<Rc<Trial>> {
        Trial::new(app, true)
    }

    pub fn effect(app: &Rc<App>) -> Option<Rc<Trial>> {
        thrivepaint_core::card::warm();
        Trial::new(app, false)
    }

    fn new(app: &Rc<App>, colors: bool) -> Option<Rc<Trial>> {
        let pic = app.pic()?;
        let subject = {
            let mut e = pic.ed.borrow_mut();
            Arc::new(if colors { e.colors() } else { e.subject() })
        };
        app.trying.set(true);
        app.changed();
        Some(Rc::new(Trial {
            app: app.clone(),
            on: RefCell::new(Some((pic, subject))),
            want: RefCell::default(),
            shown: RefCell::default(),
            busy: Cell::new(false),
            job: RefCell::default(),
            ending: Cell::new(false),
            colors,
            win: glib::WeakRef::new(),
            note: gtk::Label::builder().label("Working…").css_classes(["dim"]).opacity(0.0).margin_end(6).build(),
        }))
    }

    pub fn subject(&self) -> Option<Arc<Subject>> {
        self.on.borrow().as_ref().map(|o| o.1.clone())
    }

    pub fn show(self: &Rc<Self>, c: impl Into<Change>) {
        self.want.replace(Some(c.into()));
        if !self.busy.replace(true) {
            let t = Rc::downgrade(self);
            glib::timeout_add_local_once(SLOW, move || {
                if let Some(t) = t.upgrade().filter(|t| t.busy.get()) {
                    t.note.set_opacity(1.0);
                }
            });
            glib::spawn_future_local(self.clone().work());
        } else if let Some((since, stop)) = self.job.take() {
            glib::timeout_add_local_once(PATIENCE.saturating_sub(since.elapsed()), move || stop.stop());
        }
    }

    /// What is wanted shows already.
    fn ready(&self) -> bool {
        self.shown.borrow().as_ref().map(|s| &s.0) == self.want.borrow().as_ref()
    }

    async fn work(self: Rc<Self>) {
        while !self.ready() {
            let Some(c) = self.want.borrow().clone() else { break };
            let Some(subject) = self.subject() else { return };
            let stop = Arc::new(Stop::default());
            self.job.replace(Some((Instant::now(), stop.clone())));
            let d = c.clone();
            let Ok(px) = later(move || d.make(&subject, &stop)).await else { break };
            match &*self.on.borrow() {
                Some((pic, _)) => {
                    // Stopped halfway: something else is wanted.
                    let Some(px) = px else { continue };
                    {
                        let mut e = pic.ed.borrow_mut();
                        if self.colors { e.try_colors(px.clone()) } else { e.try_pixels(px.clone()) }
                    }
                    self.shown.replace(Some((c, px)));
                }
                // The window went away in the meantime.
                None => {
                    drop(px);
                    return self.app.tidy();
                }
            }
            self.app.canvas.redraw();
        }
        self.job.take();
        self.busy.set(false);
        self.note.set_opacity(0.0);
        if self.ending.get() {
            match self.win.upgrade() {
                Some(w) => w.close(),
                None => self.end(),
            }
        }
    }

    /// What shows becomes a step if OK was pressed, and else it is as if nothing had been.
    fn end(&self) {
        if let Some((_, stop)) = self.job.take() {
            stop.stop();
        }
        let keep = self.ending.get() && self.ready();
        let Some((pic, _)) = self.on.take() else { return };
        self.app.trying.set(false);
        self.app.hold(false);
        let mut flat = false;
        {
            let mut e = pic.ed.borrow_mut();
            e.stop_trying();
            match self.shown.take().filter(|s| keep && !s.0.nothing()) {
                Some((Change::Adjust(a), px)) => e.set_colors(&a, px),
                Some((Change::Effect(x), px)) => {
                    flat = e.doc.layer().figure().is_some();
                    e.set_pixels(x.name(), px);
                    // Rotate / Zoom is in the Layers menu: the Effects menu doesn't repeat it.
                    if !matches!(x, Effect::RotateZoom(_)) {
                        self.app.used(x);
                    }
                }
                None => {}
            }
        }
        self.app.changed();
        if flat {
            figure::flat_now(&self.app);
        }
        self.app.tidy();
    }

    /// The window round it, with buttons of its own on the left. `last` reads what is still being typed;
    /// what it holds lives as long as the window.
    pub fn window(self: &Rc<Self>, title: &str, body: &impl IsA<gtk::Widget>, more: &[&gtk::Button], last: impl Fn() + 'static) -> gtk::Window {
        let (win, ok, _) = dialog(&self.app, title, body, "OK");
        if let Some(line) = ok.parent().and_downcast::<gtk::Box>() {
            line.set_halign(gtk::Align::Fill);
            line.prepend(&self.note);
            line.prepend(&gtk::Box::builder().hexpand(true).build());
            more.iter().rev().for_each(|b| line.prepend(*b));
        }
        self.win.set(Some(&win));
        let rest: Vec<glib::WeakRef<gtk::Widget>> = more.iter().map(|b| b.upcast_ref::<gtk::Widget>().downgrade()).chain([body.upcast_ref::<gtk::Widget>().downgrade()]).collect();
        let t = self.clone();
        ok.connect_clicked(move |ok| {
            if t.ending.get() {
                return;
            }
            last();
            t.ending.set(true);
            if !t.busy.get() {
                t.win.upgrade().iter().for_each(|w| w.close());
                return;
            }
            // It takes a moment yet. Cancel still works, but not by pressing Enter twice.
            if let Some(w) = t.win.upgrade() {
                gtk::prelude::GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
            }
            ok.set_sensitive(false);
            rest.iter().filter_map(|w| w.upgrade()).for_each(|w| w.set_sensitive(false));
        });
        let t = self.clone();
        win.connect_close_request(move |_| {
            t.end();
            glib::Propagation::Proceed
        });
        win
    }

    /// Without asking anything. A window only comes when it takes long, to stop it.
    pub fn at_once(self: &Rc<Self>, c: impl Into<Change>) {
        let c = c.into();
        let name = c.name();
        self.ending.set(true);
        self.app.hold(true);
        self.show(c);
        let t = self.clone();
        glib::timeout_add_local_once(SLOW, move || {
            if t.on.borrow().is_none() {
                return;
            }
            t.app.hold(false);
            let body = gtk::Label::builder().label("Working…").width_chars(28).margin_top(6).margin_bottom(6).build();
            let (win, ok, no) = dialog(&t.app, name, &body, "OK");
            ok.set_visible(false);
            win.set_default_widget(Some(&no));
            t.win.set(Some(&win));
            let t = t.clone();
            win.connect_close_request(move |_| {
                t.end();
                glib::Propagation::Proceed
            });
            win.present();
        });
    }
}
