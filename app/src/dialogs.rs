//! The windows that ask something: a new picture, resizing, the canvas, a layer's properties.

use crate::{app::App, bars::{spin, SAMPLINGS}};
use gtk::{glib, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc};
use thrivepaint_core::{blend::BlendMode, document::Document};

pub const MOST: f64 = 65535.0;

/// A small window with OK and Cancel. Enter is OK, Esc is Cancel.
///
/// What its widgets hold of each other goes with the window, and with that the picture it was about:
/// the window lets go of them when it closes, and their signals hold each other weakly.
pub fn dialog(app: &Rc<App>, title: &str, body: &impl IsA<gtk::Widget>, ok: &str) -> (gtk::Window, gtk::Button, gtk::Button) {
    let win = gtk::Window::builder().title(title).transient_for(&app.win).modal(true).resizable(false).css_classes(["dialog"]).build();
    let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(16).margin_top(16).margin_bottom(14).margin_start(18).margin_end(18).build();
    all.append(body);
    let line = gtk::Box::builder().spacing(8).halign(gtk::Align::End).build();
    let yes = gtk::Button::builder().label(ok).css_classes(["suggested"]).build();
    let no = gtk::Button::with_label("Cancel");
    line.append(&yes);
    line.append(&no);
    all.append(&line);
    win.set_child(Some(&all));
    win.set_default_widget(Some(&yes));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(#[weak] no, #[upgrade_or] glib::Propagation::Proceed, move |_, k, _, _| {
        if k == gtk::gdk::Key::Escape {
            no.emit_clicked();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }));
    win.add_controller(keys);
    let first = gtk::EventControllerKey::new();
    first.set_propagation_phase(gtk::PropagationPhase::Capture);
    first.connect_key_pressed(glib::clone!(#[weak] yes, #[upgrade_or] glib::Propagation::Proceed, move |c, k, _, m| {
        use gtk::gdk::{Key, ModifierType};
        let focus = c.widget().and_then(|w| w.root()).and_then(|r| gtk::prelude::RootExt::focus(&r));
        // Enter is OK wherever it doesn't press a button. On its own GTK would only take in the
        // number just typed, tick a check box and open a list; the space bar does that.
        let in_a = |t: gtk::glib::Type| focus.as_ref().is_some_and(|w| w.ancestor(t).is_some());
        let pressed = in_a(gtk::Popover::static_type()) || in_a(gtk::Button::static_type()) && !in_a(gtk::DropDown::static_type());
        if matches!(k, Key::Return | Key::KP_Enter) && !pressed {
            if let Some(s) = focus.and_then(|w| w.ancestor(gtk::SpinButton::static_type())).and_downcast::<gtk::SpinButton>() {
                s.update();
            }
            yes.emit_clicked();
            return glib::Propagation::Stop;
        }
        // GTK would open its tools for programmers.
        if m.contains(ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK) && matches!(k.to_lower(), Key::i | Key::d) {
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }));
    win.add_controller(first);
    let w = win.clone();
    no.connect_clicked(move |_| w.close());
    win.connect_unrealize(|w| {
        let w = w.clone();
        glib::idle_add_local_once(move || {
            // The focus and the default button first: they hold on to the rest.
            gtk::prelude::GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
            w.set_default_widget(gtk::Widget::NONE);
            w.set_child(gtk::Widget::NONE);
        });
    });
    (win, yes, no)
}

fn grid() -> gtk::Grid {
    gtk::Grid::builder().row_spacing(8).column_spacing(10).build()
}

fn row(g: &gtk::Grid, y: i32, name: &str, w: &impl IsA<gtk::Widget>, unit: &str) {
    g.attach(&gtk::Label::builder().label(name).halign(gtk::Align::Start).build(), 0, y, 1, 1);
    w.set_halign(gtk::Align::Start);
    g.attach(w, 1, y, 1, 1);
    g.attach(&gtk::Label::builder().label(unit).halign(gtk::Align::Start).css_classes(["dim"]).build(), 2, y, 1, 1);
}

/// Width and height in pixels and on paper, which follow each other.
struct Sizes {
    w: gtk::SpinButton,
    h: gtk::SpinButton,
    /// Pixels to an inch, or to a centimetre.
    dpi: gtk::SpinButton,
    /// Inches or centimetres, for the resolution and the print size alike.
    unit: [gtk::DropDown; 2],
    print: [gtk::SpinButton; 2],
    keep: gtk::CheckButton,
    room: gtk::Label,
    /// The first row of the grid after them.
    end: i32,
}

impl Sizes {
    fn cm(&self) -> bool {
        self.unit[0].selected() == 1
    }

    /// The resolution in pixels to an inch, however it is shown.
    fn dpi(&self) -> f64 {
        self.dpi.value() * if self.cm() { 2.54 } else { 1.0 }
    }

    fn done(&self) {
        [&self.w, &self.h, &self.dpi, &self.print[0], &self.print[1]].iter().for_each(|x| x.update());
    }

    /// Typed in, or worked out from a percentage.
    fn typed(&self, yes: bool) {
        for w in [self.w.upcast_ref::<gtk::Widget>(), self.h.upcast_ref(), self.print[0].upcast_ref(), self.print[1].upcast_ref(), self.keep.upcast_ref()] {
            w.set_sensitive(yes);
        }
    }
}

/// A heading with a line after it, as the parts of a dialog are set off.
fn heading(g: &gtk::Grid, y: i32, name: &str) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    b.append(&gtk::Label::builder().label(name).css_classes(["dim"]).build());
    b.append(&gtk::Separator::builder().hexpand(true).valign(gtk::Align::Center).build());
    b.set_margin_top(4);
    g.attach(&b, 0, y, 3, 1);
}

fn sizes(app: &Rc<App>, g: &gtk::Grid, y: i32, size: (u32, u32), dpi: f64, keep: bool) -> Rc<Sizes> {
    let one = |v: f64, tip: &str, digits: u32| {
        let s = spin(if digits > 0 { 0.01 } else { 1.0 }, MOST, v, tip);
        s.set_digits(digits);
        s.set_value(v);
        s.set_activates_default(true);
        s.set_width_chars(7);
        s
    };
    // In centimetres if that is what the rulers count in, else inches.
    let cm = app.units.get() == crate::rulers::Units::Centimeters;
    let unit = [gtk::DropDown::from_strings(&["pixels/inch", "pixels/centimeter"]), gtk::DropDown::from_strings(&["inches", "centimeters"])];
    for u in &unit {
        u.set_selected(cm as u32);
    }
    let s = Rc::new(Sizes {
        w: one(size.0 as f64, "Width", 0),
        h: one(size.1 as f64, "Height", 0),
        dpi: one(if cm { dpi / 2.54 } else { dpi }, "For printing; changes no pixels", 2),
        print: [one(1.0, "Width on paper", 2), one(1.0, "Height on paper", 2)],
        unit,
        keep: gtk::CheckButton::builder().label("Keep the proportions").active(keep).build(),
        room: gtk::Label::builder().halign(gtk::Align::Start).css_classes(["dim"]).build(),
        end: y + 8,
    });
    let tall = gtk::Label::builder().halign(gtk::Align::Start).css_classes(["dim"]).build();
    // "New size" goes at the top, above anything the dialog has before these.
    g.attach(&s.room, 0, 0, 3, 1);
    g.attach(&s.keep, 0, y, 3, 1);
    heading(g, y + 1, "Pixel size");
    row(g, y + 2, "Width", &s.w, "pixels");
    row(g, y + 3, "Height", &s.h, "pixels");
    row(g, y + 4, "Resolution", &s.dpi, "");
    g.attach(&s.unit[0], 2, y + 4, 1, 1);
    heading(g, y + 5, "Print size");
    row(g, y + 6, "Width", &s.print[0], "");
    g.attach(&s.unit[1], 2, y + 6, 1, 1);
    row(g, y + 7, "Height", &s.print[1], "");
    g.attach(&tall, 2, y + 7, 1, 1);
    let busy = Rc::new(Cell::new(false));
    let ratio = size.0 as f64 / size.1 as f64;
    // What changed: 0 width, 1 height, 2 the resolution, 3 print width, 4 print height, 5 the unit.
    let follow = {
        let busy = busy.clone();
        Rc::new(glib::clone!(#[weak] s, #[weak] tall, move |what: u8| {
            if busy.replace(true) {
                return;
            }
            let per = s.dpi.value().max(0.01);
            match what {
                3 => s.w.set_value((s.print[0].value() * per).round().max(1.0)),
                4 => s.h.set_value((s.print[1].value() * per).round().max(1.0)),
                _ => {}
            }
            if s.keep.is_active() {
                if matches!(what, 1 | 4) { s.w.set_value((s.h.value() * ratio).round().max(1.0)) } else { s.h.set_value((s.w.value() / ratio).round().max(1.0)) }
            }
            let (w, h) = (s.w.value(), s.h.value());
            if what != 3 {
                s.print[0].set_value(w / per);
            }
            if what != 4 {
                s.print[1].set_value(h / per);
            }
            tall.set_text(if s.cm() { "centimeters" } else { "inches" });
            s.room.set_text(&format!("New size: {}", bytes(w * h * 4.0)));
            busy.set(false);
        }))
    };
    follow(0);
    for (i, w) in [&s.w, &s.h, &s.dpi, &s.print[0], &s.print[1]].into_iter().enumerate() {
        let f = follow.clone();
        w.connect_value_changed(move |_| f(i as u8));
    }
    // One unit for both: the resolution is shown in it, and the size on paper.
    for (i, u) in s.unit.iter().enumerate() {
        let (f, s2) = (follow.clone(), Rc::downgrade(&s));
        u.connect_selected_notify(move |u| {
            let Some(s) = s2.upgrade() else { return };
            let other = &s.unit[1 - i];
            if other.selected() != u.selected() {
                // Before the other one moves: the resolution as it was, in the new unit.
                let inch = s.dpi.value() * if u.selected() == 1 { 1.0 } else { 2.54 };
                other.set_selected(u.selected());
                s.dpi.set_value(if u.selected() == 1 { inch / 2.54 } else { inch });
                f(5);
            }
        });
    }
    s.keep.connect_toggled(move |_| follow(0));
    s
}

/// By percentage or by absolute size; the percentage greys out the rest, and fills it in.
fn by_percentage(g: &gtk::Grid, y: i32, s: &Rc<Sizes>, size: (u32, u32)) -> (gtk::CheckButton, gtk::SpinButton) {
    let by = gtk::CheckButton::with_label("By percentage");
    let absolute = gtk::CheckButton::builder().label("By absolute size").group(&by).active(true).build();
    let percent = spin(1.0, 10000.0, 100.0, "Of the size it is now");
    percent.set_width_chars(7);
    percent.set_activates_default(true);
    percent.set_sensitive(false);
    g.attach(&by, 0, y, 1, 1);
    percent.set_halign(gtk::Align::Start);
    g.attach(&percent, 1, y, 1, 1);
    g.attach(&gtk::Label::builder().label("%").halign(gtk::Align::Start).css_classes(["dim"]).build(), 2, y, 1, 1);
    g.attach(&absolute, 0, y + 1, 3, 1);
    let s2 = s.clone();
    percent.connect_value_changed(move |p| {
        let keep = s2.keep.is_active();
        s2.keep.set_active(false);
        s2.w.set_value((size.0 as f64 * p.value() / 100.0).round().max(1.0));
        s2.h.set_value((size.1 as f64 * p.value() / 100.0).round().max(1.0));
        s2.keep.set_active(keep);
    });
    let (s2, p) = (s.clone(), percent.clone());
    by.connect_toggled(move |b| {
        p.set_sensitive(b.is_active());
        s2.typed(!b.is_active());
        if b.is_active() {
            p.grab_focus();
            p.emit_by_name::<()>("value-changed", &[]);
        }
    });
    (by, percent)
}

pub fn bytes(n: f64) -> String {
    match n {
        n if n < 1e3 => format!("{n:.0} bytes"),
        n if n < 1e6 => format!("{:.1} KB", n / 1e3),
        n if n < 1e9 => format!("{:.1} MB", n / 1e6),
        n => format!("{:.2} GB", n / 1e9),
    }
}

pub fn new_image(app: &Rc<App>, size: (u32, u32)) {
    let g = grid();
    let s = sizes(app, &g, 1, size, 96.0, false);
    let (win, ok, _) = dialog(app, "New", &g, "OK");
    let (a, w) = (app.clone(), win.clone());
    ok.connect_clicked(move |_| {
        s.done();
        let mut d = Document::new(s.w.value() as u32, s.h.value() as u32, [255; 4]);
        d.dpi = s.dpi();
        w.close();
        a.add_new(d, "New Image");
    });
    win.present();
}

pub fn resize(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let (size, dpi) = {
        let e = pic.ed.borrow();
        ((e.doc.w, e.doc.h), e.doc.dpi)
    };
    let g = grid();
    // The percentage first, as Paint.NET has it: the sizes go below their radio button.
    let s = sizes(app, &g, 3, size, dpi, true);
    let (_, percent) = by_percentage(&g, 1, &s, size);
    heading(&g, s.end, "Options");
    let how = gtk::DropDown::from_strings(&SAMPLINGS.map(|s| s.0));
    row(&g, s.end + 1, "Resampling", &how, "");
    let lit = gtk::CheckButton::builder().label("Use gamma correction").active(true).tooltip_text("Mixes pixels as light, so a picture keeps its brightness made smaller").build();
    g.attach(&lit, 0, s.end + 2, 3, 1);
    let (win, ok, _) = dialog(app, "Resize", &g, "OK");
    let (a, w) = (app.clone(), win.clone());
    ok.connect_clicked(move |_| {
        percent.update();
        s.done();
        pic.ed.borrow_mut().resize(s.w.value() as u32, s.h.value() as u32, s.dpi(), SAMPLINGS[how.selected() as usize].1, lit.is_active());
        w.close();
        a.resized();
    });
    win.present();
}

pub fn canvas_size(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let (size, dpi) = {
        let e = pic.ed.borrow();
        ((e.doc.w, e.doc.h), e.doc.dpi)
    };
    let g = grid();
    let s = sizes(app, &g, 3, size, dpi, false);
    let (_, percent) = by_percentage(&g, 1, &s, size);
    heading(&g, s.end, "Options");
    let places = gtk::Grid::builder().row_spacing(2).column_spacing(2).build();
    let names = ["top left", "top", "top right", "left", "middle", "right", "bottom left", "bottom", "bottom right"];
    let anchor = Rc::new(Cell::new((1u8, 1u8)));
    let mut first: Option<gtk::ToggleButton> = None;
    for (i, name) in names.iter().enumerate() {
        let b = gtk::ToggleButton::builder().tooltip_text(format!("What is there now stays at the {name}")).width_request(30).height_request(26).css_classes(["anchor"]).build();
        match &first {
            Some(f) => b.set_group(Some(f)),
            None => first = Some(b.clone()),
        }
        b.set_active(i == 4);
        let at = ((i % 3) as u8, (i / 3) as u8);
        let anchor = anchor.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                anchor.set(at);
            }
        });
        places.attach(&b, at.0 as i32, at.1 as i32, 1, 1);
    }
    row(&g, s.end + 1, "Anchor", &places, "");
    // What the new edges of the bottom layer are filled with; the other layers' are see-through.
    let fills = ["Transparent", "Primary color", "Secondary color", "White", "Black"];
    let fill = gtk::DropDown::from_strings(&fills);
    row(&g, s.end + 2, "Fill", &fill, "");
    let (win, ok, _) = dialog(app, "Canvas Size", &g, "OK");
    let (a, w) = (app.clone(), win.clone());
    ok.connect_clicked(move |_| {
        percent.update();
        s.done();
        let o = a.o.borrow().clone();
        let with = [[0; 4], o.primary, o.secondary, [255; 4], [0, 0, 0, 255]][fill.selected() as usize % 5];
        pic.ed.borrow_mut().canvas_size(s.w.value() as u32, s.h.value() as u32, s.dpi(), anchor.get(), with);
        w.close();
        a.resized();
    });
    win.present();
}

pub fn layer_properties(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let (i, name, visible, mode, opacity) = {
        let mut e = pic.ed.borrow_mut();
        e.put_down();
        e.sharpen();
        let l = e.doc.layer();
        (e.doc.active, l.name.clone(), l.visible, l.mode, l.opacity)
    };
    let g = grid();
    let text = gtk::Entry::builder().text(&name).width_chars(26).activates_default(true).build();
    row(&g, 0, "Name", &text, "");
    let seen = gtk::CheckButton::builder().label("Visible").active(visible).build();
    row(&g, 1, "", &seen, "");
    let modes = gtk::DropDown::from_strings(&BlendMode::ALL.map(|m| m.label()));
    modes.set_selected(BlendMode::ALL.iter().position(|m| *m == mode).unwrap_or(0) as u32);
    row(&g, 2, "Blend mode", &modes, "");
    let level = gtk::Adjustment::new(opacity as f64, 0.0, 255.0, 1.0, 16.0, 0.0);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&gtk::Scale::builder().adjustment(&level).width_request(180).build());
    line.append(&gtk::SpinButton::builder().adjustment(&level).width_chars(4).activates_default(true).css_classes(["small"]).build());
    row(&g, 3, "Opacity", &line, "");
    let (win, ok, _) = dialog(app, "Layer Properties", &g, "OK");

    // Every change shows at once; only OK makes it a step.
    let set = Rc::new({
        let (text, seen, modes, level) = (text.clone(), seen.clone(), modes.clone(), level.clone());
        move |l: &mut thrivepaint_core::document::Layer| {
            l.name = text.text().to_string();
            l.visible = seen.is_active();
            l.mode = BlendMode::ALL[modes.selected() as usize];
            l.opacity = level.value().round() as u8;
        }
    });
    let show = Rc::new({
        let (a, pic, set) = (app.clone(), pic.clone(), Rc::downgrade(&set));
        move || {
            if let Some(set) = set.upgrade() {
                pic.ed.borrow_mut().try_layer(i, |l| set(l));
                a.canvas.redraw();
            }
        }
    });
    let s = show.clone();
    seen.connect_toggled(move |_| s());
    let s = show.clone();
    modes.connect_selected_notify(move |_| s());
    level.connect_value_changed(move |_| show());
    let kept = Rc::new(Cell::new(false));
    let (k, w) = (kept.clone(), win.clone());
    ok.connect_clicked(move |_| {
        k.set(true);
        w.close();
    });
    let a = app.clone();
    win.connect_close_request(move |_| {
        {
            let mut e = pic.ed.borrow_mut();
            let mut to = (*e.doc.layers[i]).clone();
            set(&mut to);
            e.stop_trying();
            let was = &e.doc.layers[i];
            let same = (&was.name, was.visible, was.mode, was.opacity) == (&to.name, to.visible, to.mode, to.opacity);
            if kept.get() && !same {
                e.set_layer(i, "Layer Properties", |l| *l = to);
            }
        }
        a.changed();
        glib::Propagation::Proceed
    });
    win.present();
    text.grab_focus();
}

pub type Answer<T> = Box<dyn FnOnce(T)>;

/// A thing to wait for and the function that says it is there.
pub fn futures<T: 'static>(_: ()) -> (Answer<T>, impl std::future::Future<Output = T>) {
    use std::task::{Poll, Waker};
    let slot: Rc<RefCell<(Option<T>, Option<Waker>)>> = Rc::new(RefCell::new((None, None)));
    let s = slot.clone();
    let send: Answer<T> = Box::new(move |v| {
        let mut s = s.borrow_mut();
        s.0 = Some(v);
        if let Some(w) = s.1.take() {
            w.wake();
        }
    });
    (send, std::future::poll_fn(move |cx| {
        let mut s = slot.borrow_mut();
        match s.0.take() {
            Some(v) => Poll::Ready(v),
            None => {
                s.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }))
}

/// GTK's file dialog crashes if it goes while the mouse still drags a heading of its list. So before
/// any window goes, whatever is held in it is let go.
pub fn let_go_before_closing() {
    fn let_go(w: &gtk::Widget) {
        w.observe_controllers().iter::<glib::Object>().flatten().filter_map(|c| c.downcast::<gtk::Gesture>().ok()).for_each(|g| g.reset());
        let mut next = w.first_child();
        while let Some(c) = next {
            let_go(&c);
            next = c.next_sibling();
        }
    }
    gtk::Window::toplevels().connect_items_changed(|list, at, _, added| {
        for w in (at..at + added).filter_map(|i| list.item(i)?.downcast::<gtk::Window>().ok()) {
            w.connect_unmap(|w| let_go(w.upcast_ref()));
        }
    });
}

/// A question with a few buttons; the answer is which one. Esc is the last.
pub async fn ask(app: &Rc<App>, text: &str, more: &str, buttons: &[&str]) -> usize {
    let last = buttons.len() - 1;
    let d = gtk::AlertDialog::builder().modal(true).message(text).detail(more).buttons(buttons.to_vec()).default_button(0).cancel_button(last as i32).build();
    d.choose_future(Some(&app.win)).await.map_or(last, |i| (i as usize).min(last))
}

