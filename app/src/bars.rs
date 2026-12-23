//! The row with the current tool's settings, and the status bar.

use crate::{app::App, canvas, choice::{path_of, Choice}, icons, options, rulers::Units, sheet::Sheet, view::View};
use gtk::{gdk, gio, graphene, gsk, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc};
use thrivepaint_core::{editor::{Options, Tool}, geom::pt, shapes::ShapeKind, stroke::{self, Cap, Dash}, transform::Sampling};

pub const SAMPLINGS: [(&str, Sampling); 4] =
    [("Bicubic", Sampling::Bicubic), ("Lanczos", Sampling::Lanczos), ("Bilinear", Sampling::Bilinear), ("Nearest Neighbor", Sampling::Nearest)];

/// A bar that fills up to where it is dragged, with its name and value on it.
pub struct Percent {
    pub sheet: Sheet,
    value: Rc<Cell<f64>>,
}

impl Percent {
    pub fn new(label: &'static str, tip: &str, value: f64) -> Percent {
        let sheet = Sheet::new(112, 24);
        sheet.set_valign(gtk::Align::Center);
        sheet.set_tooltip_text(Some(tip));
        let value = Rc::new(Cell::new(value));
        let v = value.clone();
        sheet.on_draw(move |me, s, w, h| {
            let all = graphene::Rect::new(0.0, 0.0, w, h);
            let round = gsk::RoundedRect::from_rect(all, 4.0);
            s.push_rounded_clip(&round);
            s.append_color(&gdk::RGBA::new(0.07, 0.07, 0.07, 1.0), &all);
            s.append_color(&icons::GREEN.with_alpha(0.28), &graphene::Rect::new(0.0, 0.0, w * v.get() as f32, h));
            s.pop();
            s.append_border(&round, &[1.0; 4], &[gdk::RGBA::new(0.25, 0.25, 0.25, 1.0); 4]);
            let text = me.create_pango_layout(Some(&format!("{label}: {:.0}%", v.get() * 100.0)));
            let (tw, th) = text.pixel_size();
            s.save();
            s.translate(&graphene::Point::new((w - tw as f32) / 2.0, (h - th as f32) / 2.0));
            s.append_layout(&text, &me.color());
            s.restore();
        });
        Percent { sheet, value }
    }

    pub fn set(&self, to: f64) {
        self.value.set(to);
        self.sheet.queue_draw();
    }

    pub fn on_change(&self, f: impl Fn(f64) + 'static) {
        let f = Rc::new(f);
        let set = {
            let (v, s, f) = (self.value.clone(), self.sheet.clone(), f.clone());
            Rc::new(move |to: f64| {
                v.set((to.clamp(0.0, 1.0) * 100.0).round() / 100.0);
                s.queue_draw();
                f(v.get());
            })
        };
        let g = gtk::GestureDrag::new();
        let (s1, s2) = (set.clone(), set.clone());
        let me = self.sheet.clone();
        g.connect_drag_begin(move |_, x, _| s1(x / me.width() as f64));
        let me = self.sheet.clone();
        g.connect_drag_update(move |g, dx, _| {
            if let Some((x, _)) = g.start_point() {
                s2((x + dx) / me.width() as f64);
            }
        });
        self.sheet.add_controller(g);
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE);
        let v = self.value.clone();
        wheel.connect_scroll(move |_, _, dy| {
            set(v.get() - dy * 0.05);
            gtk::glib::Propagation::Stop
        });
        self.sheet.add_controller(wheel);
    }
}

type Shows = Box<dyn Fn(&Options)>;
pub type When = fn(Tool, &Options) -> bool;

pub struct Bars {
    /// All of it, and the part of it that moves along when it doesn't fit.
    pub row: gtk::Box,
    options: gtk::Box,
    pub tool: gtk::DropDown,
    groups: RefCell<Vec<(gtk::Widget, When)>>,
    /// Puts every control the way the settings are.
    shows: RefCell<Vec<Shows>>,
    pub size: gtk::SpinButton,
    pub shape: Rc<Choice>,
    pub caps: (Rc<Choice>, Rc<Choice>),
    pub dash: Rc<Choice>,
    finish: gtk::Button,

    pub status: gtk::Box,
    hint: gtk::Label,
    dims: gtk::Label,
    place: gtk::Label,
    /// Pixels, inches or centimeters.
    units: gtk::MenuButton,
    zoom: gtk::Scale,
    zoom_text: gtk::Entry,
    setting: Cell<bool>,
}

pub fn drop_down(items: &[&str], tip: &str) -> gtk::DropDown {
    let d = gtk::DropDown::from_strings(items);
    d.set_tooltip_text(Some(tip));
    d.set_focus_on_click(false);
    d.set_valign(gtk::Align::Center);
    d
}

/// The first widget of a kind inside another.
pub fn part_of<T: IsA<gtk::Widget>>(w: &gtk::Widget) -> Option<T> {
    let mut c = w.first_child();
    while let Some(w) = c {
        if let Some(t) = w.downcast_ref::<T>() {
            return Some(t.clone());
        }
        if let Some(t) = part_of(&w) {
            return Some(t);
        }
        c = w.next_sibling();
    }
    None
}

/// The list opened by a drop-down takes the keys; they go back to the canvas afterwards.
pub fn on_pick(app: &Rc<App>, d: &gtk::DropDown, f: impl Fn(&Rc<App>, usize) + 'static) {
    let a = app.clone();
    d.connect_selected_notify(move |d| {
        if !a.bars.setting.get() {
            f(&a, d.selected() as usize);
        }
    });
    let a = app.clone();
    part_of::<gtk::Popover>(d.upcast_ref()).expect("it has a list").connect_closed(move |_| a.keys_to_canvas());
}

pub fn spin(lo: f64, hi: f64, value: f64, tip: &str) -> gtk::SpinButton {
    let s = gtk::SpinButton::builder().adjustment(&gtk::Adjustment::new(value, lo, hi, 1.0, 10.0, 0.0)).width_chars(4).max_width_chars(5).valign(gtk::Align::Center).css_classes(["small"]).build();
    s.set_tooltip_text(Some(tip));
    s
}

/// The same for what needn't be whole: half pixels and such can be typed in.
pub fn fine(lo: f64, hi: f64, value: f64, tip: &str) -> gtk::SpinButton {
    let s = spin(lo, hi, value, tip);
    s.set_digits(2);
    let show = |s: &gtk::SpinButton| {
        let text = format!("{:.2}", s.value());
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if s.text() != text {
            s.set_text(text);
        }
        gtk::glib::Propagation::Stop
    };
    s.connect_output(show);
    // What isn't a number leaves it as it was.
    s.connect_input(|s| Some(Ok(s.text().trim().replace(',', ".").parse().unwrap_or(s.value()))));
    show(&s);
    s
}

pub fn label(t: &str) -> gtk::Label {
    gtk::Label::builder().label(t).css_classes(["dim"]).build()
}

pub fn line(parts: &[&gtk::Widget]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    parts.iter().for_each(|p| b.append(*p));
    b
}

/// Buttons of which one is down.
pub fn one_of(all: Vec<gtk::ToggleButton>) -> (gtk::Box, Rc<Vec<gtk::ToggleButton>>) {
    let b = gtk::Box::builder().css_classes(["linked-tight"]).valign(gtk::Align::Center).build();
    all[1..].iter().for_each(|t| t.set_group(Some(&all[0])));
    all[0].set_active(true);
    all.iter().for_each(|t| b.append(t));
    (b, Rc::new(all))
}

/// The shape, dash and line-end pickers.
pub fn pickers() -> (Rc<Choice>, Rc<Choice>, (Rc<Choice>, Rc<Choice>)) {
    let mut counts: Vec<(&str, usize)> = vec![];
    let mut kinds: Vec<&'static str> = vec![];
    for (name, of) in ShapeKind::GROUPS {
        counts.push((name, of.len()));
        kinds.extend(of.iter().map(|k| k.label()));
    }
    let shape = Choice::new("Shape (A and Shift+A)", kinds, &counts, 8, (22, 22), Rc::new(|i, me, s, w, h| {
        let kind = ShapeKind::all().nth(i).unwrap_or_default();
        // Flat ones look like themselves only when they are flat.
        let (pw, ph) = match kind {
            ShapeKind::Rectangle | ShapeKind::RoundedRectangle | ShapeKind::Ellipse | ShapeKind::Trapezoid | ShapeKind::Parallelogram => (18.0, 13.0),
            ShapeKind::Arrow | ShapeKind::NotchedArrow | ShapeKind::PentagonArrow | ShapeKind::ChevronArrow => (18.0, 14.0),
            _ => (17.0, 17.0),
        };
        s.save();
        s.translate(&graphene::Point::new((w - pw) / 2.0, (h - ph) / 2.0));
        let path = path_of(&kind.outline(pw as f64, ph as f64, 4.0));
        s.append_fill(&path, gsk::FillRule::EvenOdd, &icons::GREEN.with_alpha(0.25));
        s.append_stroke(&path, &gsk::Stroke::new(1.4), &me.color());
        s.restore();
    }));
    let dash = Choice::new("Dashes ( . )", Dash::ALL.map(|d| d.label()).to_vec(), &[("", 5)], 1, (46, 18), Rc::new(|i, me, s, w, h| {
        let mid = h as f64 / 2.0;
        let rings = stroke::outline(&[pt(1.0, mid), pt(w as f64 - 1.0, mid)], false, 2.5, Dash::ALL[i], Default::default(), false);
        s.append_fill(&path_of(&rings), gsk::FillRule::Winding, &me.color());
    }));
    let cap = |tip, end: bool| {
        Choice::new(tip, Cap::ALL.map(|c| c.label()).to_vec(), &[("", 4)], 1, (26, 18), Rc::new(move |i, me: &Sheet, s: &gtk::Snapshot, w: f32, h: f32| {
            let (w, mid) = (w as f64, h as f64 / 2.0);
            let path = if end { [pt(-4.0, mid), pt(w - 4.0, mid)] } else { [pt(w + 4.0, mid), pt(4.0, mid)] };
            let rings = stroke::outline(&path, false, 3.5, Dash::Solid, (Cap::Flat, Cap::ALL[i]), false);
            s.push_clip(&graphene::Rect::new(0.0, 0.0, w as f32, h));
            s.append_fill(&path_of(&rings), gsk::FillRule::Winding, &me.color());
            s.pop();
        }))
    };
    let caps = (cap("How the line starts ( , )", false), cap("How the line ends ( / )", true));
    (shape, dash, caps)
}

impl Bars {
    pub fn new() -> Bars {
        let options = gtk::Box::builder().spacing(6).build();
        let names: Vec<&str> = Tool::ALL.iter().map(|t| t.label()).collect();
        let tool = drop_down(&names, "Tool");
        options.append(&tool);
        // Too narrow a window: the wheel moves the row along.
        let slide = gtk::ScrolledWindow::builder().child(&options).hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::Never).propagate_natural_width(true).build();
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let s = slide.clone();
        wheel.connect_scroll(move |_, _, dy| {
            let a = s.hadjustment();
            a.set_value(a.value() + dy * 60.0);
            gtk::glib::Propagation::Proceed
        });
        slide.add_controller(wheel);
        let finish = gtk::Button::builder().label("Finish").css_classes(["flat", "finish"]).tooltip_text("Done with this one (Enter)").focus_on_click(false).valign(gtk::Align::Center).visible(false).build();
        let row = gtk::Box::builder().spacing(8).css_classes(["options"]).build();
        row.append(&slide);
        row.append(&finish);

        let (shape, dash, caps) = pickers();

        let status = gtk::Box::builder().spacing(10).css_classes(["status"]).build();
        let hint = gtk::Label::builder().halign(gtk::Align::Start).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let dims = gtk::Label::builder().css_classes(["numbers"]).tooltip_text("Size of the picture").build();
        let place = gtk::Label::builder().css_classes(["numbers"]).width_chars(11).tooltip_text("Where the pointer is").build();
        let zoom = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
        zoom.set_width_request(130);
        zoom.set_focus_on_click(false);
        let zoom_text = gtk::Entry::builder().width_chars(6).max_width_chars(6).css_classes(["small"]).tooltip_text("Zoom: type a percentage").build();
        let units = gtk::MenuButton::builder().label("px").direction(gtk::ArrowType::Up).tooltip_text("Units of measurement").focus_on_click(false).css_classes(["flat", "units"]).build();
        let list = gio::Menu::new();
        for u in Units::ALL {
            list.append(Some(u.label()), Some(&format!("win.{}", u.id())));
        }
        units.set_menu_model(Some(&list));
        status.append(&hint);
        status.append(&dims);
        status.append(&place);
        status.append(&units);
        Bars {
            row, options, tool, groups: RefCell::default(), shows: RefCell::default(), size: fine(1.0, 2000.0, 2.0, "Width in pixels ([ and ])"), shape, caps, dash, finish,
            status, hint, dims, place, units, zoom, zoom_text, setting: Cell::new(false),
        }
    }

    /// Adds a control to the row, seen only with the tools it is for.
    pub fn add(&self, w: &impl IsA<gtk::Widget>, when: When) {
        self.options.append(w);
        self.groups.borrow_mut().push((w.clone().upcast(), when));
    }

    pub fn show(&self, f: impl Fn(&Options) + 'static) {
        self.shows.borrow_mut().push(Box::new(f));
    }

    pub fn wire(app: &Rc<App>) {
        options::wire(app);
        let b = &app.bars;
        on_pick(app, &b.tool, |a, i| a.set_tool(Tool::ALL[i]));
        let a = app.clone();
        b.finish.connect_clicked(move |_| a.run("finish"));

        let a = app.clone();
        b.status.append(&icons::button("fit", "Fit to the window; again: back to what it was (Ctrl+B)", move || a.run("fit")));
        let a = app.clone();
        b.status.append(&icons::button("minus", "Zoom out (Ctrl+-)", move || a.run("zoom-out")));
        b.status.append(&b.zoom);
        let a = app.clone();
        b.status.append(&icons::button("plus", "Zoom in (Ctrl++)", move || a.run("zoom-in")));
        b.status.append(&b.zoom_text);
        let a = app.clone();
        b.zoom.connect_value_changed(move |s| {
            if !a.bars.setting.get() {
                let z = 0.01 * 6400f64.powf(s.value());
                let z = if (z.ln()).abs() < 0.06 { 1.0 } else { z };
                canvas::change_view(&a, |v, size, doc| v.zoom_at(size, thrivepaint_core::geom::pt(size.0 / 2.0, size.1 / 2.0), z, doc));
            }
        });
        let a = app.clone();
        b.zoom_text.connect_activate(move |e| {
            if let Ok(z) = e.text().trim().trim_end_matches('%').trim().parse::<f64>() {
                canvas::change_view(&a, |v, size, doc| v.zoom_at(size, thrivepaint_core::geom::pt(size.0 / 2.0, size.1 / 2.0), z / 100.0, doc));
            }
            a.canvas.sheet.grab_focus();
            canvas::show_view(&a);
        });
    }

    /// The controls for a tool, the way its settings are.
    pub fn show_options(&self, t: Tool, o: &Options) {
        self.setting.set(true);
        self.tool.set_selected(Tool::ALL.iter().position(|o| *o == t).unwrap_or(0) as u32);
        self.shows.borrow().iter().for_each(|f| f(o));
        self.setting.set(false);
        self.show_groups(t, o);
    }

    pub fn show_groups(&self, t: Tool, o: &Options) {
        for (w, when) in self.groups.borrow().iter() {
            w.set_visible(when(t, o));
        }
    }

    /// The controls are being put right, not used.
    pub fn setting(&self) -> bool {
        self.setting.get()
    }

    pub fn show_finish(&self, on: bool) {
        self.finish.set_visible(on);
    }

    pub fn show_status(&self, text: &str) {
        if self.hint.text() != text {
            self.hint.set_text(text);
        }
    }

    pub fn show_size(&self, text: &str) {
        self.dims.set_text(text);
    }

    pub fn show_place(&self, text: &str) {
        self.place.set_text(text);
    }

    pub fn show_units(&self, u: Units) {
        self.units.set_label(u.short());
    }

    pub fn show_zoom(&self, v: Option<View>) {
        self.setting.set(true);
        self.zoom.set_sensitive(v.is_some());
        self.zoom_text.set_sensitive(v.is_some());
        if let Some(v) = v {
            self.zoom.set_value(slide(v.zoom));
            if !self.zoom_text.has_focus() {
                let p = v.zoom * 100.0;
                self.zoom_text.set_text(&if p < 10.0 && p.fract() > 0.05 { format!("{p:.1}%") } else { format!("{p:.0}%") });
            }
        }
        self.setting.set(false);
    }
}

/// Where the zoom slider stands for a zoom.
fn slide(zoom: f64) -> f64 {
    (zoom / 0.01).ln() / 6400f64.ln()
}
