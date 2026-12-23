//! Save Options: what can be set for a kind of file, with the picture as it will be in the file
//! and how large that gets. As in Paint.NET the settings are on the left and the preview on the right.

use crate::{app::{App, later}, canvas, controls::*, dialogs::{bytes, dialog}, sheet::Sheet, view::{Blocks, View}};
use gtk::{gdk, glib, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc, sync::{Arc, OnceLock}, time::Duration};
use thrivepaint_core::{
    document::Document,
    effect::Stop,
    files::{self, dds, Chroma, Flat, Kind, Options, Reduce, PRESETS, SPEEDS},
    geom::{pt, Pt, Rect},
    transform::Sampling,
};

type Made = Result<(Arc<Vec<u8>>, Document), String>;

struct Window {
    app: Rc<App>,
    kind: Kind,
    /// The picture, and the same without layers once that was needed.
    from: Arc<(Document, OnceLock<Flat>)>,
    want: Cell<Options>,
    /// The file that shows, and what it was made with.
    made: RefCell<Option<(Options, Arc<Vec<u8>>)>>,
    stop: RefCell<Option<Arc<Stop>>>,
    busy: Cell<bool>,
    /// OK was pressed: it ends as soon as the file is there.
    ending: Cell<bool>,
    over: Cell<bool>,
    /// What can't always be set, and when it can.
    when: RefCell<Vec<(glib::WeakRef<gtk::Box>, fn(&Window, &Options) -> bool)>>,
    // The preview.
    picture: RefCell<Option<Document>>,
    changed: Cell<bool>,
    blocks: RefCell<Blocks>,
    view: Cell<View>,
    size: Cell<(f64, f64)>,
    pointer: Cell<Pt>,
    checks: gdk::Texture,
    sheet: glib::WeakRef<Sheet>,
    head: glib::WeakRef<gtk::Label>,
    zoom: glib::WeakRef<gtk::Button>,
    ok: glib::WeakRef<gtk::Button>,
    left: glib::WeakRef<gtk::Box>,
    win: glib::WeakRef<gtk::Window>,
}

impl Window {
    fn doc(&self) -> (f64, f64) {
        (self.from.0.w as f64, self.from.0.h as f64)
    }

    fn set(self: &Rc<Self>, f: impl FnOnce(&mut Options)) {
        let mut o = self.want.get();
        f(&mut o);
        if o != self.want.replace(o) {
            self.show();
        }
    }

    /// Makes the file once more. What is being made for settings that are gone already is dropped.
    fn show(self: &Rc<Self>) {
        let o = self.want.get();
        for (w, on) in self.when.borrow().iter() {
            w.upgrade().iter().for_each(|w| w.set_sensitive(on(self, &o)));
        }
        if self.busy.replace(true) {
            self.stop.borrow().iter().for_each(|s| s.stop());
            return;
        }
        let me = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if let Some(me) = me.upgrade().filter(|m| m.busy.get()) {
                me.say("Preview, working…");
            }
        });
        glib::spawn_future_local(self.clone().work());
    }

    fn say(&self, text: &str) {
        self.head.upgrade().iter().for_each(|h| h.set_text(text));
    }

    /// The file that is wanted is there.
    fn ready(&self) -> bool {
        self.made.borrow().as_ref().map(|m| m.0) == Some(self.want.get())
    }

    /// What OK does.
    fn end(&self) {
        let now = self.ready();
        self.ending.set(true);
        self.left.upgrade().iter().for_each(|w| w.set_sensitive(false));
        self.ok.upgrade().iter().for_each(|w| w.set_sensitive(false));
        if let Some(w) = self.win.upgrade() {
            // It takes a moment yet. Cancel still works, but not by pressing Enter twice.
            gtk::prelude::GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
            if now {
                w.close();
            }
        }
    }

    async fn work(self: Rc<Self>) {
        while !self.over.get() && !self.ready() {
            let (o, kind, from, stop) = (self.want.get(), self.kind, self.from.clone(), Arc::new(Stop::default()));
            self.stop.replace(Some(stop.clone()));
            let make = move || -> Made {
                let file = from.1.get_or_init(|| Flat::of(&from.0)).encode(kind, &o, &stop)?;
                let shows = if stop.on() { Err(String::new()) } else { files::read(&file).map(|r| r.doc) }?;
                Ok((Arc::new(file), shows))
            };
            let made = later(make).await;
            if self.want.get() != o {
                continue;
            }
            let wrong = match made {
                Ok(Ok((file, shows))) => {
                    self.say(&format!("Preview, file size: {}", bytes(file.len() as f64)));
                    self.made.replace(Some((o, file)));
                    self.picture.replace(Some(shows));
                    self.changed.set(true);
                    self.sheet.upgrade().iter().for_each(|s| s.queue_draw());
                    None
                }
                Ok(Err(e)) => Some(e),
                Err(()) => Some("something went wrong".into()),
            };
            self.ok.upgrade().iter().for_each(|b| b.set_sensitive(wrong.is_none()));
            if let Some(e) = wrong {
                self.say(&format!("This can't be saved: {e}"));
                self.ending.set(false);
                self.left.upgrade().iter().for_each(|w| w.set_sensitive(true));
                break;
            }
        }
        self.stop.take();
        self.busy.set(false);
        if self.ending.get() {
            self.win.upgrade().iter().for_each(|w| w.close());
        }
        if self.over.get() {
            self.app.tidy();
        }
    }

    fn look(&self, f: impl FnOnce(&mut View, (f64, f64), (f64, f64))) {
        let mut v = self.view.get();
        f(&mut v, self.size.get(), self.doc());
        self.view.set(v);
        self.zoom.upgrade().iter().for_each(|b| b.set_label(&format!("{}%", (v.zoom * 100.0).round())));
        self.sheet.upgrade().iter().for_each(|s| s.queue_draw());
    }

    fn draw(&self, sheet: &Sheet, s: &gtk::Snapshot, size: (f64, f64)) {
        if self.size.replace(size) != size {
            let mut v = self.view.get();
            v.settle(size, self.doc());
            self.view.set(v);
        }
        if let Some(d) = &*self.picture.borrow() {
            let dirty = if self.changed.take() { d.bounds() } else { Rect::EMPTY };
            canvas::draw_picture(sheet, s, Some(&self.checks), &self.view.get(), size, self.doc(), |shows, zoom| self.blocks.borrow_mut().look(d, dirty, shows, zoom));
        }
    }

    // ---- the settings ----

    /// A heading with something to set under it.
    fn part(&self, to: &gtk::Box, name: &str, w: &impl IsA<gtk::Widget>, on: fn(&Window, &Options) -> bool) -> gtk::Box {
        let b = column();
        if !name.is_empty() {
            b.append(&heading(name));
        }
        w.set_halign(gtk::Align::Start);
        b.append(w);
        to.append(&b);
        self.when.borrow_mut().push((b.downgrade(), on));
        b
    }

    fn pick(self: &Rc<Self>, to: &gtk::Box, name: &str, items: Vec<&str>, now: usize, on: fn(&Window, &Options) -> bool, set: impl Fn(&mut Options, usize) + 'static) {
        let d = gtk::DropDown::from_strings(&items);
        d.set_selected(now as u32);
        let me = self.clone();
        d.connect_selected_notify(move |d| me.set(|o| set(o, d.selected() as usize)));
        self.part(to, name, &d, on);
    }

    fn slide(self: &Rc<Self>, to: &gtk::Box, name: &'static str, (lo, hi, home): (f64, f64, f64), now: f64, on: fn(&Window, &Options) -> bool, set: impl Fn(&mut Options, f64) + 'static) -> gtk::Box {
        let s = slider_of(&knob(name, lo, hi, home, ""), 120);
        s.level.set_value(now);
        let me = self.clone();
        s.level.connect_value_changed(move |l| me.set(|o| set(o, l.value())));
        self.part(to, name, &s.row, on)
    }

    fn check(self: &Rc<Self>, to: &gtk::Box, name: &str, now: bool, on: fn(&Window, &Options) -> bool, set: impl Fn(&mut Options, bool) + 'static) {
        let b = gtk::CheckButton::builder().label(name).active(now).build();
        let me = self.clone();
        b.connect_toggled(move |b| me.set(|o| set(o, b.is_active())));
        self.part(to, "", &b, on);
    }

    /// One of a few, each a round button.
    fn radios(self: &Rc<Self>, to: &gtk::Box, name: &str, items: &[&str], now: usize, on: fn(&Window, &Options) -> bool, set: impl Fn(&mut Options, usize) + 'static) {
        let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).build();
        let set = Rc::new(set);
        let mut first: Option<gtk::CheckButton> = None;
        for (i, label) in items.iter().enumerate() {
            let r = gtk::CheckButton::builder().label(*label).active(i == now).build();
            match &first {
                Some(f) => r.set_group(Some(f)),
                None => first = Some(r.clone()),
            }
            let (me, set) = (self.clone(), set.clone());
            r.connect_toggled(move |r| {
                if r.is_active() {
                    me.set(|o| set(o, i));
                }
            });
            b.append(&r);
        }
        self.part(to, name, &b, on);
    }

    /// Everything there is to set for this kind, as it is set now.
    fn fill(self: &Rc<Self>, to: &gtk::Box) {
        while let Some(c) = to.first_child() {
            to.remove(&c);
        }
        self.when.borrow_mut().clear();
        let (o, kind, home) = (self.want.get(), self.kind, Options::of(self.kind));
        let always = |_: &Window, _: &Options| true;
        let with_loss = |_: &Window, o: &Options| !o.lossless;
        let few = |w: &Window, o: &Options| o.reduces(w.kind);
        if matches!(kind, Kind::Jpeg | Kind::Avif | Kind::Heic | Kind::JpegXl | Kind::JpegXr | Kind::WebP) {
            self.slide(to, "Quality", (1.0, 100.0, home.quality as f64), o.quality as f64, with_loss, |o, v| o.quality = v as u8);
            // A JPEG XR is lossless at 100.
            if !matches!(kind, Kind::Jpeg | Kind::JpegXr) {
                self.check(to, "Lossless", o.lossless, always, |o, v| o.lossless = v);
            }
            if kind == Kind::Avif {
                self.check(to, "Lossless alpha", o.lossless_alpha, with_loss, |o, v| o.lossless_alpha = v);
            }
        }
        if matches!(kind, Kind::Jpeg | Kind::Avif | Kind::Heic) {
            let now = Chroma::ALL.iter().position(|c| *c == o.chroma).unwrap_or(0);
            self.pick(to, "Chroma Subsampling", Chroma::ALL.map(|c| c.label()).to_vec(), now, with_loss, |o, i| o.chroma = Chroma::ALL[i]);
        }
        match kind {
            Kind::Avif => {
                let now = SPEEDS.iter().position(|s| s.1 == o.effort).unwrap_or(1);
                self.pick(to, "Encoder Preset", SPEEDS.map(|s| s.0).to_vec(), now, always, |o, i| o.effort = SPEEDS[i].1);
            }
            Kind::WebP => {
                self.pick(to, "Preset", PRESETS.to_vec(), o.preset as usize, with_loss, |o, i| o.preset = i as u8);
                self.slide(to, "Effort", (0.0, 6.0, home.effort as f64), o.effort as f64, always, |o, v| o.effort = v as u8);
            }
            Kind::JpegXl => {
                self.slide(to, "Effort", (1.0, 9.0, home.effort as f64), o.effort as f64, always, |o, v| o.effort = v as u8);
            }
            _ => {}
        }
        let depths = Options::depths(kind);
        if !depths.is_empty() {
            let now = depths.iter().position(|d| *d == o.depth).unwrap_or(0);
            self.pick(to, "Bit Depth", depths.iter().map(|d| d.label()).collect(), now, always, |o, i| o.depth = depths[i]);
        }
        if matches!(kind, Kind::Png | Kind::Bmp | Kind::Tiff | Kind::Gif) {
            let now = Reduce::ALL.iter().position(|r| *r == o.reduce).unwrap_or(0);
            self.pick(to, "Quantization algorithm", Reduce::ALL.map(|r| r.label()).to_vec(), now, few, |o, i| o.reduce = Reduce::ALL[i]);
            self.slide(to, "Dithering level", (0.0, 8.0, home.dither as f64), o.dither as f64, few, |o, v| o.dither = v as u32);
        }
        if matches!(kind, Kind::Png | Kind::Gif) {
            let b = self.slide(to, "Transparency threshold", (0.0, 255.0, home.threshold as f64), o.threshold as f64, few, |o, v| o.threshold = v as u8);
            let text = "Pixels with an alpha value less than the threshold will be fully transparent.";
            b.append(&gtk::Label::builder().label(text).wrap(true).max_width_chars(30).xalign(0.0).css_classes(["dim", "small-text"]).build());
        }
        match kind {
            Kind::Png => self.check(to, "Interlaced", o.interlaced, always, |o, v| o.interlaced = v),
            Kind::Tga => self.check(to, "Compress (RLE)", o.rle, always, |o, v| o.rle = v),
            _ => {}
        }
        if kind == Kind::Dds {
            // In Paint.NET's order, and with what a format has no use for greyed out.
            let names = dds::FORMATS.iter().map(|f| f.label).collect();
            self.pick(to, "Format", names, o.dds as usize, always, |o, i| o.dds = i as u8);
            self.check(to, "Error diffusion dithering", o.dds_dither, |_, o| dds::FORMATS.get(o.dds as usize).is_some_and(|f| f.dithers()), |o, v| o.dds_dither = v);
            self.pick(to, "BC6H / BC7 Compression Speed", dds::SPEEDS.to_vec(), o.dds_speed as usize, |_, o| dds::FORMATS.get(o.dds as usize).is_some_and(|f| f.has_speed()), |o, i| o.dds_speed = i as u8);
            self.radios(to, "Error Metric", &["Perceptual", "Uniform"], o.uniform as usize, |_, o| dds::FORMATS.get(o.dds as usize).is_some_and(|f| f.has_metric()), |o, i| o.uniform = i == 1);
            self.check(to, "Cube Map from crossed image", o.cube, always, |o, v| o.cube = v);
            self.check(to, "Generate Mip Maps", o.mips, always, |o, v| o.mips = v);
            let now = Sampling::ALL.iter().position(|s| *s == o.mip_sampling).unwrap_or(1);
            self.pick(to, "", Sampling::ALL.map(|s| s.label()).to_vec(), now, |_, o| o.mips, |o, i| o.mip_sampling = Sampling::ALL[i]);
            self.check(to, "Use gamma correction", o.mip_gamma, |_, o| o.mips, |o, v| o.mip_gamma = v);
        }
        let back = gtk::Button::builder().label("Defaults").halign(gtk::Align::Start).margin_top(6).build();
        let (me, all) = (Rc::downgrade(self), to.downgrade());
        back.connect_clicked(move |_| {
            if let (Some(me), Some(all)) = (me.upgrade(), all.upgrade()) {
                let o = Options::of(me.kind);
                let same = me.want.replace(o) == o;
                // Not from inside the button that goes with the rest.
                glib::idle_add_local_once(move || {
                    me.fill(&all);
                    all.last_child().iter().for_each(|b| {
                        b.grab_focus();
                    });
                    if !same {
                        me.show();
                    }
                });
            }
        });
        to.append(&back);
        for (w, on) in self.when.borrow().iter() {
            w.upgrade().iter().for_each(|w| w.set_sensitive(on(self, &o)));
        }
    }
}

/// Asks how to save it, and has the file ready. `None`: cancelled.
pub async fn options(app: &Rc<App>, doc: Document, kind: Kind, start: Options) -> Option<(Options, Arc<Vec<u8>>)> {
    let head = heading("Preview");
    let sheet = Sheet::new(360, 300);
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);
    sheet.set_overflow(gtk::Overflow::Hidden);
    sheet.set_cursor_from_name(Some("grab"));
    let zoom = gtk::Button::builder().label("100%").focus_on_click(false).css_classes(["flat", "small-text"]).tooltip_text("All of it, or its own size again. Ctrl and the wheel zoom, dragging moves it.").build();
    let middle = pt(doc.w as f64 / 2.0, doc.h as f64 / 2.0);
    let me = Rc::new(Window {
        app: app.clone(),
        kind,
        from: Arc::new((doc, OnceLock::new())),
        want: Cell::new(start),
        made: RefCell::default(),
        stop: RefCell::default(),
        busy: Cell::new(false),
        ending: Cell::new(false),
        over: Cell::new(false),
        when: RefCell::default(),
        picture: RefCell::default(),
        changed: Cell::new(false),
        blocks: RefCell::default(),
        view: Cell::new(View { zoom: 1.0, centre: middle, fit: false, before: None }),
        size: Cell::new((0.0, 0.0)),
        pointer: Cell::new(pt(0.0, 0.0)),
        checks: canvas::checks(),
        sheet: sheet.downgrade(),
        head: head.downgrade(),
        zoom: zoom.downgrade(),
        ok: glib::WeakRef::new(),
        left: glib::WeakRef::new(),
        win: glib::WeakRef::new(),
    });

    let m = me.clone();
    sheet.on_draw(move |w, s, wide, high| m.draw(w, s, (wide as f64, high as f64)));
    let (m, last) = (me.clone(), Cell::new(pt(0.0, 0.0)));
    on_drag(&sheet, move |x, y, _, first| {
        let was = last.replace(pt(x, y));
        if !first {
            m.look(|v, size, doc| {
                v.pan(was.x - x, was.y - y, doc);
                v.settle(size, doc);
            });
        }
    });
    let over = gtk::EventControllerMotion::new();
    let m = me.clone();
    over.connect_motion(move |_, x, y| m.pointer.set(pt(x, y)));
    sheet.add_controller(over);
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    let m = me.clone();
    wheel.connect_scroll(move |c, dx, dy| {
        let k = if c.unit() == gdk::ScrollUnit::Wheel { 1.0 } else { 1.0 / 72.0 };
        let keys = c.current_event_state();
        m.look(|v, size, doc| {
            if keys.contains(gdk::ModifierType::CONTROL_MASK) {
                v.zoom_at(size, m.pointer.get(), canvas::zoomed(v.zoom, dy * k), doc);
            } else {
                let (dx, dy) = if keys.contains(gdk::ModifierType::SHIFT_MASK) && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
                v.pan(dx * k * 72.0, dy * k * 72.0, doc);
                v.settle(size, doc);
            }
        });
        glib::Propagation::Stop
    });
    sheet.add_controller(wheel);
    let m = Rc::downgrade(&me);
    zoom.connect_clicked(move |_| {
        let Some(m) = m.upgrade() else { return };
        m.look(|v, size, doc| {
            let was = v.zoom;
            v.fit_to(size, doc, true);
            if v.zoom == was || was < 1.0 {
                v.zoom = 1.0;
            }
            v.settle(size, doc);
        });
    });

    let top = gtk::Box::builder().spacing(8).build();
    head.set_hexpand(true);
    head.set_ellipsize(gtk::pango::EllipsizeMode::End);
    top.append(&head);
    top.append(&zoom);
    let right = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    right.append(&top);
    right.append(&gtk::Frame::builder().child(&sheet).build());
    let left = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).margin_end(4).build();
    me.fill(&left);
    let held = gtk::ScrolledWindow::builder().child(&left).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_width(true).propagate_natural_height(true).build();
    let body = gtk::Box::builder().spacing(18).build();
    body.append(&held);
    body.append(&right);
    let (win, ok, _) = dialog(app, &format!("Save Options: {}", kind.label()), &body, "OK");
    me.ok.set(Some(&ok));
    me.left.set(Some(&left));
    me.win.set(Some(&win));
    win.set_resizable(true);
    let room = app.win.surface().and_then(|s| s.display().monitor_at_surface(&s)).map_or((1280, 800), |m| (m.geometry().width(), m.geometry().height()));
    win.set_default_size((room.0 - 60).min(940), (room.1 - 120).min(600));
    me.show();

    let (tell, answer) = crate::dialogs::futures(());
    let m = me.clone();
    ok.connect_clicked(move |_| m.end());
    let tell = RefCell::new(Some(tell));
    win.connect_close_request(move |_| {
        me.over.set(true);
        me.app.tidy();
        me.stop.borrow().iter().for_each(|s| s.stop());
        if let Some(tell) = tell.borrow_mut().take() {
            let keep = me.ending.get() && me.ready();
            tell(me.made.take().filter(|_| keep));
        }
        glib::Propagation::Proceed
    });
    win.present();
    on_ok(&win);
    answer.await
}
