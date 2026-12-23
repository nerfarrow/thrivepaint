//! Save Options for 3D models: what can be set for a kind of file, and the model as it is in the
//! file. That one is read back from what was written, and can be turned.

use crate::{app::{App, later}, controls::*, dialogs::{bytes, dialog}, figure::{about, UPS}, icons, sheet::Sheet};
use gtk::{gdk, glib, graphene, pango, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc, sync::Arc, time::Duration};
use thrivepaint_core::{
    effect::Stop,
    geom::{pt, Mods, Pt},
    model::{figure::GRAY, Detail, Figure, Keep, Kind, Looks, Pose, Solid, Written},
    open::Hold,
};

/// So long after the last turn it is drawn finely.
const REST: Duration = Duration::from_millis(140);
/// How wide and high the picture that is laid over it can get.
const PICTURES: [u32; 4] = [1024, 2048, 4096, 8192];

type Made = Result<(Arc<Written>, Arc<Solid>, Option<Arc<Solid>>), String>;
type On = fn(&Keep) -> bool;

/// The file that was made, with what it was made for and what stands in it: as it is, and as a slicer sees it.
struct File {
    keep: Keep,
    written: Arc<Written>,
    solid: Arc<Solid>,
    sliced: Option<Arc<Solid>>,
}

struct Window {
    app: Rc<App>,
    from: Arc<Figure>,
    kind: Kind,
    name: String,
    want: Cell<Keep>,
    made: RefCell<Option<File>>,
    stop: RefCell<Option<Arc<Stop>>>,
    busy: Cell<bool>,
    /// OK was pressed: it ends as soon as the file is there.
    ending: Cell<bool>,
    over: Cell<bool>,
    when: RefCell<Vec<(glib::WeakRef<gtk::Box>, On)>>,
    /// The preview shows the colors that a slicer makes of it.
    sliced: Cell<bool>,
    // The preview.
    shows: RefCell<Option<Figure>>,
    /// It counts what it has to show; that and whether it was drawn finely is known of what it shows.
    turns: Cell<u64>,
    drawn: Cell<(u64, bool)>,
    drawing: Cell<bool>,
    texture: RefCell<Option<gdk::Texture>>,
    size: Cell<(u32, u32)>,
    grip: Cell<Option<(Pt, Pose)>>,
    sheet: glib::WeakRef<Sheet>,
    head: glib::WeakRef<gtk::Label>,
    foot: glib::WeakRef<gtk::Label>,
    filaments: glib::WeakRef<gtk::Box>,
    ok: glib::WeakRef<gtk::Button>,
    left: glib::WeakRef<gtk::Box>,
    win: glib::WeakRef<gtk::Window>,
}

/// Whether there is anything to ask about it.
pub fn any(f: &Figure, kind: Kind) -> bool {
    f.has_colors() || f.pose.group.is_some() || kind == Kind::Obj
}

impl Window {
    fn set(self: &Rc<Self>, f: impl FnOnce(&mut Keep)) {
        let mut k = self.want.get();
        f(&mut k);
        if k != self.want.replace(k) {
            self.make();
        }
    }

    /// Writes the file once more. What is being written for settings that are gone already is dropped.
    fn make(self: &Rc<Self>) {
        let k = self.want.get();
        for (w, on) in self.when.borrow().iter() {
            w.upgrade().iter().for_each(|w| w.set_sensitive(on(&k)));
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
        self.made.borrow().as_ref().is_some_and(|m| m.keep == self.want.get())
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
            let (keep, kind, from, name, stop) = (self.want.get(), self.kind, self.from.clone(), self.name.clone(), Arc::new(Stop::default()));
            self.stop.replace(Some(stop.clone()));
            let make = move || -> Made {
                let w = from.write(kind, &name, env!("CARGO_PKG_VERSION"), &keep, &stop)?;
                let solid = w.back(kind, false, &stop)?;
                let sliced = if w.filaments.is_empty() { None } else { Some(Arc::new(w.back(kind, true, &stop)?)) };
                Ok((Arc::new(w), Arc::new(solid), sliced))
            };
            let made = later(make).await;
            if self.want.get() != keep {
                continue;
            }
            let wrong = match made {
                Ok(Ok((written, solid, sliced))) => {
                    let size: usize = written.files.iter().map(|f| f.1.len()).sum();
                    let n = written.files.len();
                    self.say(&if n > 1 { format!("Preview, {n} files: {}", bytes(size as f64)) } else { format!("Preview, file size: {}", bytes(size as f64)) });
                    self.show_filaments(&written);
                    self.made.replace(Some(File { keep, written, solid, sliced }));
                    self.show();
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

    // ---- the preview ----

    /// What stands in the file, seen the way it was seen before.
    fn show(self: &Rc<Self>) {
        let made = self.made.borrow();
        let Some(m) = &*made else { return };
        let solid = m.sliced.as_ref().filter(|_| self.sliced.get()).unwrap_or(&m.solid).clone();
        let pose = self.shows.borrow().as_ref().map_or(self.from.pose, |f| f.pose);
        let mut looks: Looks = pose.looks;
        // Everything else comes from the file.
        (looks.style.color, looks.style.own_colors, looks.style.outline) = (GRAY, true, 0.0);
        let size = self.size.get();
        let mut f = Figure::new(solid, size, looks);
        f.look_from(pose.turn, pose.tilt, pose.roll);
        f.fit(size);
        let (faces, wide) = f.shows();
        self.foot.upgrade().iter().for_each(|l| l.set_text(&format!("{}. Drag to turn it.", about(&f.solid, faces, wide))));
        self.shows.replace(Some(f));
        self.again();
    }

    fn again(self: &Rc<Self>) {
        self.turns.set(self.turns.get() + 1);
        if !self.drawing.replace(true) {
            glib::spawn_future_local(self.clone().draw());
        }
    }

    async fn draw(self: Rc<Self>) {
        while !self.over.get() {
            let now = self.turns.get();
            let fine = match self.drawn.get() {
                (n, true) if n == now => break,
                (n, _) => n == now,
            };
            if fine {
                glib::timeout_future(REST).await;
                if self.turns.get() != now {
                    continue;
                }
            }
            let (Some(f), (w, h)) = (self.shows.borrow().clone(), self.size.get()) else { break };
            let how = if fine { Detail::Fine } else { Detail::Rough(1.0) };
            let Ok(Some(px)) = later(move || f.draw((w, h), how, &Stop::default()).map(|d| d.pixels())).await else { break };
            self.texture.replace(Some(icons::texture(w, h, &px)));
            self.drawn.set((now, fine));
            self.sheet.upgrade().iter().for_each(|s| s.queue_draw());
        }
        self.drawing.set(false);
    }

    fn paint(self: &Rc<Self>, sheet: &Sheet, s: &gtk::Snapshot, (w, h): (f32, f32)) {
        let k = sheet.scale_factor() as f32;
        let size = ((w * k).round().max(1.0) as u32, (h * k).round().max(1.0) as u32);
        if self.size.replace(size) != size {
            if let Some(f) = &mut *self.shows.borrow_mut() {
                f.fit(size);
            }
            // Not while it is being drawn.
            let me = Rc::downgrade(self);
            glib::idle_add_local_once(move || me.upgrade().iter().for_each(|m| m.again()));
        }
        if let Some(t) = &*self.texture.borrow() {
            s.append_texture(t, &graphene::Rect::new(0.0, 0.0, w, h));
        }
    }

    fn look(self: &Rc<Self>, f: impl FnOnce(&mut Figure)) {
        if let Some(x) = &mut *self.shows.borrow_mut() {
            f(x);
        }
        self.again();
    }

    /// Which number stands for which color.
    fn show_filaments(&self, w: &Written) {
        let Some(to) = self.filaments.upgrade() else { return };
        while let Some(c) = to.first_child() {
            to.remove(&c);
        }
        for (i, c) in w.filaments.iter().enumerate() {
            let one = Sheet::new(26, 26);
            let c = *c;
            one.set_tooltip_text(Some(&format!("Filament {}: #{:02X}{:02X}{:02X}", i + 1, c[0], c[1], c[2])));
            one.on_draw(move |w, s, wide, high| {
                let area = graphene::Rect::new(0.0, 0.0, wide, high);
                s.append_color(&rgba(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0), &area);
                let t = w.create_pango_layout(Some(&(i + 1).to_string()));
                let dark = c[0] as u32 * 3 + c[1] as u32 * 6 + c[2] as u32 > 1300;
                let (tw, th) = t.pixel_size();
                s.translate(&graphene::Point::new(((wide as i32 - tw) / 2) as f32, ((high as i32 - th) / 2) as f32));
                s.append_layout(&t, &if dark { rgba(0.0, 0.0, 0.0, 1.0) } else { rgba(1.0, 1.0, 1.0, 1.0) });
            });
            to.append(&one);
        }
    }

    // ---- the settings ----

    /// A heading with something to set under it.
    fn part(&self, to: &gtk::Box, name: &str, w: &impl IsA<gtk::Widget>, on: On) -> gtk::Box {
        let b = column();
        if !name.is_empty() {
            b.append(&heading(name));
        }
        w.set_halign(gtk::Align::Start);
        b.append(w);
        to.append(&b);
        b.set_sensitive(on(&self.want.get()));
        self.when.borrow_mut().push((b.downgrade(), on));
        b
    }

    fn pick(self: &Rc<Self>, to: &gtk::Box, name: &str, items: &[&str], now: usize, on: On, set: impl Fn(&mut Keep, usize) + 'static) {
        let d = gtk::DropDown::from_strings(items);
        d.set_selected(now as u32);
        let me = self.clone();
        d.connect_selected_notify(move |d| me.set(|k| set(k, d.selected() as usize)));
        self.part(to, name, &d, on);
    }

    fn fill(self: &Rc<Self>, to: &gtk::Box) {
        let (k, colors) = (self.want.get(), self.from.has_colors());
        let words = |text: &str| gtk::Label::builder().label(text).wrap(true).max_width_chars(34).xalign(0.0).css_classes(["dim", "small-text"]).build();
        if let Some(g) = self.from.pose.group.and_then(|g| self.from.solid.groups.get(g)) {
            let name: String = g.name.chars().take(24).chain((g.name.chars().count() > 24).then_some('…')).collect();
            self.pick(to, "What", &[&format!("Only {name}"), "All that is in the file"], k.whole as usize, |_| true, |k, i| k.whole = i == 1);
        }
        if colors && !self.kind.colors() {
            to.append(&words(&format!("{} files have no colors: only the shape is saved. 3MF, OBJ, PLY and glTF keep what is painted on it.", self.kind.label())));
        } else if colors {
            let b = gtk::CheckButton::builder().label("Its colors").active(k.colors).build();
            let me = self.clone();
            b.connect_toggled(move |b| me.set(|k| k.colors = b.is_active()));
            self.part(to, "", &b, |_| true);
        }
        if colors && self.kind == Kind::ThreeMf {
            let s = slider_of(&knob("Filaments", 1.0, 16.0, 4.0, ""), 120);
            s.level.set_value(k.filaments as f64);
            let me = self.clone();
            s.level.connect_value_changed(move |l| me.set(|k| k.filaments = l.value().round() as u8));
            let b = self.part(to, "Filaments", &s.row, |k| k.colors);
            let row = gtk::Box::builder().spacing(3).margin_top(4).build();
            b.append(&row);
            self.filaments.set(Some(&row));
            b.append(&words("For Bambu Studio and OrcaSlicer: every place gets the one that is nearest to its color. Other programs find the colors themselves in the file."));
        }
        if self.from.is_painted() && matches!(self.kind, Kind::Obj | Kind::Gltf) {
            let now = PICTURES.iter().position(|p| *p == k.texture).unwrap_or(2);
            self.pick(to, "Picture for what is painted, at most", &PICTURES.map(|p| format!("{p} × {p}")).each_ref().map(|s| s.as_str()), now, |k| k.colors, |k, i| k.texture = PICTURES[i]);
        }
        if self.kind == Kind::Obj {
            let now = UPS.iter().position(|u| u.1 == k.up).unwrap_or(0);
            self.pick(to, "Up", &UPS.map(|u| u.0), now, |_| true, |k, i| k.up = UPS[i].1);
        }
    }
}

/// Asks how to save it, and has the files ready. `None`: cancelled.
pub async fn options(app: &Rc<App>, from: Arc<Figure>, kind: Kind, name: String, start: Keep) -> Option<(Keep, Arc<Written>)> {
    let head = heading("Preview");
    let foot = gtk::Label::builder().xalign(0.0).css_classes(["dim", "small-text"]).ellipsize(pango::EllipsizeMode::End).build();
    let sheet = Sheet::new(380, 320);
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);
    sheet.set_overflow(gtk::Overflow::Hidden);
    sheet.set_cursor_from_name(Some("grab"));
    let colors = kind == Kind::ThreeMf && from.has_colors();
    let me = Rc::new(Window {
        app: app.clone(),
        from,
        kind,
        name,
        want: Cell::new(start),
        made: RefCell::default(),
        stop: RefCell::default(),
        busy: Cell::new(false),
        ending: Cell::new(false),
        over: Cell::new(false),
        when: RefCell::default(),
        sliced: Cell::new(true),
        shows: RefCell::default(),
        turns: Cell::new(0),
        drawn: Cell::new((0, true)),
        drawing: Cell::new(false),
        texture: RefCell::default(),
        size: Cell::new((380, 320)),
        grip: Cell::new(None),
        sheet: sheet.downgrade(),
        head: head.downgrade(),
        foot: foot.downgrade(),
        filaments: glib::WeakRef::new(),
        ok: glib::WeakRef::new(),
        left: glib::WeakRef::new(),
        win: glib::WeakRef::new(),
    });

    let m = me.clone();
    sheet.on_draw(move |w, s, wide, high| m.paint(w, s, (wide, high)));
    let m = me.clone();
    let scale = sheet.downgrade();
    on_drag(&sheet, move |x, y, button, first| {
        let k = scale.upgrade().map_or(1.0, |s| s.scale_factor() as f64);
        let p = pt(x * k, y * k);
        if first {
            m.grip.set(m.shows.borrow().as_ref().map(|f| (p, f.pose)));
        } else if let Some((from, pose)) = m.grip.get() {
            m.look(|f| {
                f.pose = pose;
                f.pose = f.dragged(if button == 3 { Hold::Turn } else { Hold::Spin }, from, p, Mods::default());
            });
        }
    });
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let m = me.clone();
    wheel.connect_scroll(move |c, _, dy| {
        let k = if c.unit() == gdk::ScrollUnit::Wheel { 1.0 } else { 1.0 / 72.0 };
        let (w, h) = m.size.get();
        m.look(|f| f.pose.resize(f.pose.size * 1.25f64.powf(-dy * k), pt(w as f64 / 2.0, h as f64 / 2.0)));
        glib::Propagation::Stop
    });
    sheet.add_controller(wheel);

    let top = gtk::Box::builder().spacing(8).build();
    head.set_hexpand(true);
    head.set_ellipsize(pango::EllipsizeMode::End);
    top.append(&head);
    if colors {
        let which = gtk::DropDown::from_strings(&["As a slicer sees it", "All its colors"]);
        let m = me.clone();
        which.connect_selected_notify(move |d| {
            m.sliced.set(d.selected() == 0);
            m.show();
        });
        top.append(&which);
    }
    let right = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    right.append(&top);
    right.append(&gtk::Frame::builder().child(&sheet).build());
    right.append(&foot);
    let left = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_end(4).build();
    me.fill(&left);
    let held = gtk::ScrolledWindow::builder().child(&left).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_width(true).propagate_natural_height(true).build();
    let body = gtk::Box::builder().spacing(18).build();
    body.append(&held);
    body.append(&right);
    let (win, ok, _) = dialog(app, &format!("Save 3D Model: {}", kind.label()), &body, "OK");
    me.ok.set(Some(&ok));
    me.left.set(Some(&left));
    me.win.set(Some(&win));
    win.set_resizable(true);
    let room = app.win.surface().and_then(|s| s.display().monitor_at_surface(&s)).map_or((1280, 800), |m| (m.geometry().width(), m.geometry().height()));
    win.set_default_size((room.0 - 60).min(940), (room.1 - 120).min(600));
    me.make();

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
            tell(me.made.take().filter(|_| keep).map(|f| (f.keep, f.written)));
        }
        glib::Propagation::Proceed
    });
    win.present();
    on_ok(&win);
    answer.await
}
