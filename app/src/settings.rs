//! The Settings window (the gear at the top right) and what it sets: how thrivePaint looks and
//! behaves, which tool it starts with and how its toolbar is set then. Kept in settings.ini,
//! beside window.ini, as soon as anything changes. As in Paint.NET, page by page, less the ones
//! that would have nothing to do here (Updates, Plugin Errors).

use crate::{app::{later, App}, bars::When, canvas, controls, icons, options::{self, Group, Parts}, view, wrap};
use gtk::{gdk, glib, prelude::*};
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use thrivepaint_core::{
    blend::BlendMode,
    card::{self, Device},
    editor::{Align, DrawMode, Fit, Options, Shape, Tool},
    gradient,
    open::Curve,
    pattern::Fill,
    selection::Combine,
    shapes::ShapeKind,
    stroke::{Cap, Dash},
    transform::Sampling,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prefs {
    pub animations: bool,
    /// Tools, History, Layers and Colors let the picture show through while the pointer is away.
    pub translucent: bool,
    /// A picture can be scrolled until its edge is in the middle of the window.
    pub overscroll: bool,
    /// Drawing past the edge of the window scrolls the picture along.
    pub auto_scroll: bool,
    /// Hiding the layer being worked on goes to the nearest one that still shows.
    pub nearest_layer: bool,
    pub shadow: bool,
    /// Round the picture: `border` instead of thrive's own gray.
    pub own_border: bool,
    pub border: [u8; 3],
    /// How bright the squares behind see-through parts are, 0.25 to 1.
    pub checks: f64,
    /// A pen's pressure may set how big the brush is.
    pub pen: bool,
    /// The graphics card draws the window. Read when the program starts.
    pub card: bool,
    pub start_tool: Tool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            animations: true,
            translucent: true,
            overscroll: true,
            auto_scroll: true,
            nearest_layer: false,
            shadow: true,
            own_border: false,
            border: [128; 3],
            checks: CHECKS,
            pen: true,
            card: true,
            start_tool: Tool::Paintbrush,
        }
    }
}

const CHECKS: f64 = 0.75;

/// The toolbar to start with: set from the toolbar as it was, with the Color Picker's "after a
/// click" and when it was taken.
#[derive(Clone)]
struct Start {
    o: Options,
    after_pick: u8,
    when: String,
}

thread_local! {
    static NOW: Cell<Prefs> = Cell::new(Prefs::default());
    /// What the program started with, for what only counts from then on.
    static AT_START: Cell<Prefs> = Cell::new(Prefs::default());
    static TOOLBAR: RefCell<Option<Start>> = const { RefCell::new(None) };
    static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
    static SHOWN_AFTER: Cell<Option<Duration>> = const { Cell::new(None) };
    static LOOK: OnceCell<gtk::CssProvider> = const { OnceCell::new() };
    static OPEN: RefCell<glib::WeakRef<gtk::Window>> = RefCell::default();
    /// A pen has drawn, whether or not the screen's list of devices names it.
    static PEN_SEEN: Cell<bool> = const { Cell::new(false) };
    /// What works the effects out: nothing said, the best graphics card.
    static EFFECTS: RefCell<Device> = RefCell::default();
}

const PROCESSOR: &str = "processor";

fn set_effects(d: Device) {
    card::set_device(d.clone());
    EFFECTS.set(d);
}

pub fn now() -> Prefs {
    NOW.get()
}

fn file() -> PathBuf {
    glib::user_config_dir().join("thrivepaint").join("settings.ini")
}

/// Before GTK starts: reads the settings, and leaves the graphics card out of the drawing if they say so.
pub fn start() {
    STARTED.set(Some(Instant::now()));
    let f = glib::KeyFile::new();
    if f.load_from_file(file(), glib::KeyFileFlags::NONE).is_ok() {
        read(&f);
    }
    AT_START.set(now());
    if !now().card && std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "cairo");
    }
}

fn read(f: &glib::KeyFile) {
    let d = Prefs::default();
    let yes = |k: &str, d: bool| f.boolean("settings", k).unwrap_or(d);
    let border = f.string("settings", "border").ok().and_then(|s| {
        let n: Vec<u8> = s.split(' ').filter_map(|n| n.parse().ok()).collect();
        <[u8; 3]>::try_from(n).ok()
    });
    NOW.set(Prefs {
        animations: yes("animations", d.animations),
        translucent: yes("translucent", d.translucent),
        overscroll: yes("overscroll", d.overscroll),
        auto_scroll: yes("auto_scroll", d.auto_scroll),
        nearest_layer: yes("nearest_layer", d.nearest_layer),
        shadow: yes("shadow", d.shadow),
        own_border: yes("own_border", d.own_border),
        border: border.unwrap_or(d.border),
        checks: f.double("settings", "checks").ok().filter(|c| c.is_finite()).map_or(d.checks, |c| c.clamp(0.25, 1.0)),
        pen: yes("pen", d.pen),
        card: yes("card", d.card),
        start_tool: f.string("tools", "start").ok().and_then(|s| Tool::ALL.iter().copied().find(|t| t.label() == s.as_str())).unwrap_or(d.start_tool),
    });
    TOOLBAR.set(toolbar_of(f));
    set_effects(match f.string("settings", "effects").ok() {
        Some(s) if s == PROCESSOR => Device::Processor,
        Some(s) if !s.is_empty() => Device::Card(s.to_string()),
        _ => Device::Best,
    });
}

fn save() {
    let p = now();
    let f = glib::KeyFile::new();
    for (k, v) in [
        ("animations", p.animations),
        ("translucent", p.translucent),
        ("overscroll", p.overscroll),
        ("auto_scroll", p.auto_scroll),
        ("nearest_layer", p.nearest_layer),
        ("shadow", p.shadow),
        ("own_border", p.own_border),
        ("pen", p.pen),
        ("card", p.card),
    ] {
        f.set_boolean("settings", k, v);
    }
    f.set_string("settings", "border", &p.border.map(|n| n.to_string()).join(" "));
    f.set_double("settings", "checks", p.checks);
    match EFFECTS.with_borrow(|e| e.clone()) {
        Device::Best => {}
        Device::Card(name) => f.set_string("settings", "effects", &name),
        Device::Processor => f.set_string("settings", "effects", PROCESSOR),
    }
    f.set_string("tools", "start", p.start_tool.label());
    TOOLBAR.with_borrow(|t| {
        if let Some(t) = t {
            write_toolbar(&f, t);
        }
    });
    let to = file();
    if let Some(dir) = to.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = f.save_to_file(&to) {
        eprintln!("thrivepaint: {}: {e}", to.display());
    }
}

/// How the toolbar starts.
pub fn toolbar() -> (Options, u8) {
    TOOLBAR.with_borrow(|t| t.as_ref().map_or((Options::default(), 0), |t| (t.o.clone(), t.after_pick)))
}

// ---- the toolbar, as words ----

fn word<T: std::fmt::Debug>(t: T) -> String {
    format!("{t:?}")
}

fn of_word<T: std::fmt::Debug + Copy>(s: &str, all: impl IntoIterator<Item = T>) -> Option<T> {
    all.into_iter().find(|t| word(*t) == s)
}

fn write_toolbar(f: &glib::KeyFile, t: &Start) {
    let o = &t.o;
    let l = &o.letters;
    let shape = match o.size {
        Shape::Any => "Any".to_string(),
        Shape::Ratio(a, b) => format!("Ratio {a} {b}"),
        Shape::Size(a, b) => format!("Size {a} {b}"),
    };
    for (k, v) in [
        ("set", t.when.clone()),
        ("size", o.tip.size.to_string()),
        ("hardness", o.tip.hardness.to_string()),
        ("spacing", o.tip.spacing.to_string()),
        ("smooth", o.tip.smooth.to_string()),
        ("spline", o.tip.spline.to_string()),
        ("pressure", o.pressure.to_string()),
        ("blend", o.blend.map_or("Overwrite".into(), word)),
        ("combine", word(o.combine)),
        ("smooth_selection", o.smooth_selection.to_string()),
        ("select_size", shape),
        ("sampling", word(o.sampling)),
        ("gamma", o.gamma.to_string()),
        ("pick_all", o.pick_all.to_string()),
        ("pick_size", o.pick_size.to_string()),
        ("after_pick", t.after_pick.to_string()),
        ("shape", word(o.shape)),
        ("draw", word(o.draw)),
        ("corner", o.corner.to_string()),
        ("dash", word(o.dash)),
        ("caps", format!("{:?} {:?}", o.caps.0, o.caps.1)),
        ("curve", word(o.curve)),
        ("fill", o.fill.0.to_string()),
        ("tolerance", o.tolerance.to_string()),
        ("global", o.global.to_string()),
        ("straight", o.straight.to_string()),
        ("gradient", word(o.gradient)),
        ("repeat", word(o.repeat)),
        ("fade", o.fade.to_string()),
        ("recolor_second", o.recolor_second.to_string()),
        ("font", l.family.clone()),
        ("font_size", l.size.to_string()),
        ("fixed", l.fixed.to_string()),
        ("bold", l.bold.to_string()),
        ("italic", l.italic.to_string()),
        ("underline", l.underline.to_string()),
        ("strike", l.strike.to_string()),
        ("align", word(l.align)),
        ("fit", word(l.fit)),
    ] {
        f.set_string("toolbar", k, &v);
    }
}

fn toolbar_of(f: &glib::KeyFile) -> Option<Start> {
    let get = |k: &str| f.string("toolbar", k).ok().map(|s| s.to_string());
    let when = get("set")?;
    let num = |k: &str, lo: f64, hi: f64| get(k).and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).map(|v| v.clamp(lo, hi));
    let yes = |k: &str| get(k).and_then(|s| s.parse::<bool>().ok());
    let one = |k: &str| get(k);
    let mut o = Options::default();
    macro_rules! put {
        ($to:expr, $v:expr) => {
            if let Some(v) = $v {
                $to = v;
            }
        };
    }
    put!(o.tip.size, num("size", 1.0, 2000.0));
    put!(o.tip.hardness, num("hardness", 0.0, 1.0));
    put!(o.tip.spacing, num("spacing", 0.01, 10.0));
    put!(o.tip.smooth, yes("smooth"));
    put!(o.tip.spline, yes("spline"));
    put!(o.pressure, yes("pressure"));
    put!(o.blend, one("blend").and_then(|s| if s == "Overwrite" { Some(None) } else { of_word(&s, BlendMode::ALL).map(Some) }));
    put!(o.combine, one("combine").and_then(|s| of_word(&s, Combine::ALL)));
    put!(o.smooth_selection, yes("smooth_selection"));
    put!(o.size, one("select_size").and_then(|s| {
        let w: Vec<&str> = s.split(' ').collect();
        let n = |i: usize| w.get(i).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
        match w[0] {
            "Any" => Some(Shape::Any),
            "Ratio" => Some(Shape::Ratio(n(1)?, n(2)?)),
            "Size" => Some(Shape::Size(n(1)?, n(2)?)),
            _ => None,
        }
    }));
    put!(o.sampling, one("sampling").and_then(|s| of_word(&s, Sampling::ALL)));
    put!(o.gamma, yes("gamma"));
    put!(o.pick_all, yes("pick_all"));
    put!(o.pick_size, one("pick_size").and_then(|s| s.parse().ok()).filter(|n| [1, 3, 5, 11, 31, 51].contains(n)));
    put!(o.shape, one("shape").and_then(|s| of_word(&s, ShapeKind::all())));
    put!(o.draw, one("draw").and_then(|s| of_word(&s, [DrawMode::Outline, DrawMode::Filled, DrawMode::Both])));
    put!(o.corner, num("corner", 0.0, 2000.0));
    put!(o.dash, one("dash").and_then(|s| of_word(&s, Dash::ALL)));
    put!(o.caps, one("caps").and_then(|s| {
        let (a, b) = s.split_once(' ')?;
        Some((of_word(a, Cap::ALL)?, of_word(b, Cap::ALL)?))
    }));
    put!(o.curve, one("curve").and_then(|s| of_word(&s, Curve::ALL)));
    put!(o.fill, one("fill").and_then(|s| s.parse::<u8>().ok()).and_then(|n| Fill::all().find(|f| f.0 == n)));
    put!(o.tolerance, num("tolerance", 0.0, 1.0));
    put!(o.global, yes("global"));
    put!(o.straight, yes("straight"));
    put!(o.gradient, one("gradient").and_then(|s| of_word(&s, gradient::Kind::ALL)));
    put!(o.repeat, one("repeat").and_then(|s| of_word(&s, gradient::Repeat::ALL)));
    put!(o.fade, yes("fade"));
    put!(o.recolor_second, yes("recolor_second"));
    put!(o.letters.family, one("font").filter(|s| !s.is_empty()));
    put!(o.letters.size, num("font_size", 1.0, 2000.0));
    put!(o.letters.fixed, yes("fixed"));
    put!(o.letters.bold, yes("bold"));
    put!(o.letters.italic, yes("italic"));
    put!(o.letters.underline, yes("underline"));
    put!(o.letters.strike, yes("strike"));
    put!(o.letters.align, one("align").and_then(|s| of_word(&s, [Align::Left, Align::Center, Align::Right])));
    put!(o.letters.fit, one("fit").and_then(|s| of_word(&s, [Fit::Smooth, Fit::Sharp, Fit::Sharpest])));
    let after_pick = one("after_pick").and_then(|s| s.parse::<u8>().ok()).filter(|n| *n <= 2).unwrap_or(0);
    Some(Start { o, after_pick, when })
}

// ---- in effect ----

/// Once the window is built: the settings in effect, and an eye on pens coming and going.
pub fn wire(app: &Rc<App>) {
    if let Some(seat) = gdk::Display::default().and_then(|d| d.default_seat()) {
        let a = app.clone();
        seat.connect_device_added(move |_, _| a.show_toolbar());
        let a = app.clone();
        seat.connect_device_removed(move |_, _| a.show_toolbar());
    }
    app.win.connect_map(|_| {
        if SHOWN_AFTER.get().is_none() {
            SHOWN_AFTER.set(STARTED.get().map(|s| s.elapsed()));
        }
    });
    apply(app);
}

fn apply(app: &Rc<App>) {
    let p = now();
    if let Some(s) = gtk::Settings::default() {
        s.set_property("gtk-enable-animations", p.animations);
    }
    view::OVERSCROLL.set(p.overscroll);
    let css = if p.own_border { format!(".desk {{ background: rgb({}, {}, {}); }}", p.border[0], p.border[1], p.border[2]) } else { String::new() };
    LOOK.with(|l| {
        let l = l.get_or_init(|| {
            let l = gtk::CssProvider::new();
            if let Some(d) = gdk::Display::default() {
                gtk::style_context_add_provider_for_display(&d, &l, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
            }
            l
        });
        l.load_from_string(&css);
    });
    app.canvas.checks.replace(canvas::checks());
    for panel in app.panels() {
        panel.fade();
    }
    if !p.overscroll {
        canvas::change_view(app, |v, size, doc| v.keep_in(size, doc));
    }
    canvas::show_view(app);
    app.canvas.redraw();
    app.show_toolbar();
}

fn change(app: &Rc<App>, f: impl FnOnce(&mut Prefs)) {
    let mut p = now();
    f(&mut p);
    if p != now() {
        NOW.set(p);
        save();
        apply(app);
    }
}

/// The pens and drawing tablets the screen knows of, by name.
pub fn pens() -> Vec<String> {
    gdk::Display::default()
        .and_then(|d| d.default_seat())
        .map(|s| s.devices(gdk::SeatCapabilities::TABLET_STYLUS).iter().map(|d| d.name().to_string()).collect())
        .unwrap_or_default()
}

/// The toolbar offers pen pressure.
pub fn pen_here() -> bool {
    now().pen && (PEN_SEEN.get() || !pens().is_empty())
}

/// A pen has drawn: from now on the toolbar offers pen pressure, even if the screen's list of
/// devices never named it.
pub fn saw_pen(app: &Rc<App>) {
    if !PEN_SEEN.replace(true) {
        app.show_toolbar();
    }
}

// ---- the window ----

/// A page, and what it does each time it is shown.
struct Page {
    name: &'static str,
    icon: &'static str,
    body: gtk::Widget,
    shown: Option<Box<dyn Fn()>>,
}

pub fn open(app: &Rc<App>) {
    if let Some(w) = OPEN.with_borrow(|o| o.upgrade()) {
        w.present();
        return;
    }
    let win = gtk::Window::builder().title("Settings").transient_for(&app.win).modal(true).default_width(780).default_height(540).css_classes(["dialog"]).build();
    let pages = [ui_page(app), canvas_page(app), tools_page(app), pen_page(app), graphics_page(app), color_page(), diagnostics_page(app)];
    let stack = gtk::Stack::builder().hexpand(true).vexpand(true).build();
    let list = gtk::ListBox::builder().css_classes(["rows", "settings-list"]).width_request(200).build();
    for p in &pages {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.append(&icons::icon(p.icon, 22));
        line.append(&gtk::Label::new(Some(p.name)));
        list.append(&gtk::ListBoxRow::builder().child(&line).build());
        let scroll = gtk::ScrolledWindow::builder().child(&p.body).hscrollbar_policy(gtk::PolicyType::Never).build();
        stack.add_named(&scroll, Some(p.name));
    }
    let pages = Rc::new(pages);
    let (s, all) = (stack.clone(), pages.clone());
    list.connect_row_selected(move |_, row| {
        let Some(p) = row.and_then(|r| all.get(r.index() as usize)) else { return };
        s.set_visible_child_name(p.name);
        if let Some(f) = &p.shown {
            f();
        }
    });
    list.select_row(list.row_at_index(0).as_ref());
    let side = gtk::Frame::builder().child(&list).css_classes(["settings-side"]).build();
    let middle = gtk::Box::builder().spacing(12).vexpand(true).build();
    middle.append(&side);
    middle.append(&stack);
    let close = gtk::Button::with_label("Close");
    let w = win.clone();
    close.connect_clicked(move |_| w.close());
    let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_top(12).margin_bottom(12).margin_start(12).margin_end(12).build();
    all.append(&middle);
    let line = gtk::Box::builder().halign(gtk::Align::End).build();
    line.append(&close);
    all.append(&line);
    win.set_child(Some(&all));
    let keys = gtk::EventControllerKey::new();
    let w = win.clone();
    keys.connect_key_pressed(move |_, k, _, _| {
        if k == gdk::Key::Escape {
            w.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(keys);
    let a = app.clone();
    win.connect_close_request(move |_| {
        a.keys_to_canvas();
        glib::Propagation::Proceed
    });
    OPEN.with_borrow_mut(|o| o.set(Some(&win)));
    win.present();
}

fn page() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).margin_end(10).css_classes(["settings-page"]).build()
}

/// Words under a setting, as many lines as they need.
fn note(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).wrap(true).max_width_chars(80).xalign(0.0).halign(gtk::Align::Start).css_classes(["dim"]).build()
}

fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).halign(gtk::Align::Start).css_classes(["settings-heading"]).build()
}

/// A line that says how things are: one with a warning in it shows that.
fn status(text: &str, warn: bool) -> gtk::Label {
    let l = note(text);
    if warn {
        l.add_css_class("warn");
    }
    l
}

fn check(app: &Rc<App>, label: &str, get: fn(&Prefs) -> bool, put: fn(&mut Prefs, bool)) -> gtk::CheckButton {
    let c = gtk::CheckButton::builder().label(label).active(get(&now())).build();
    let a = app.clone();
    c.connect_toggled(move |c| change(&a, |p| put(p, c.is_active())));
    c
}

fn ui_page(app: &Rc<App>) -> Page {
    let b = page();
    b.append(&check(app, "Animations", |p| p.animations, |p, v| p.animations = v));
    b.append(&check(app, "Translucent windows: Tools, History, Layers and Colors let the picture show through while the pointer is away", |p| p.translucent, |p, v| p.translucent = v));
    b.append(&check(app, "Scrolling past the edge of the picture", |p| p.overscroll, |p, v| p.overscroll = v));
    b.append(&check(app, "Scroll along when drawing past the edge of the window", |p| p.auto_scroll, |p, v| p.auto_scroll = v));
    b.append(&check(app, "After hiding a layer, go to the nearest one that shows", |p| p.nearest_layer, |p, v| p.nearest_layer = v));
    for c in b.observe_children().iter::<glib::Object>().flatten().filter_map(|w| w.downcast::<gtk::CheckButton>().ok()) {
        if let Some(l) = c.last_child().and_downcast::<gtk::Label>() {
            l.set_wrap(true);
            l.set_max_width_chars(80);
            l.set_xalign(0.0);
        }
    }
    b.append(&note("thrivePaint has thrive's dark look, and its words are in English."));
    Page { name: "User Interface", icon: "page-ui", body: b.upcast(), shown: None }
}

fn canvas_page(app: &Rc<App>) -> Page {
    let b = page();
    b.append(&check(app, "A shadow round the picture", |p| p.shadow, |p, v| p.shadow = v));
    let own = check(app, "A color of my own round the picture", |p| p.own_border, |p, v| p.own_border = v);
    b.append(&own);
    let c = now().border;
    let a = app.clone();
    let color = controls::color("The color round the picture", [c[0], c[1], c[2], 255], false, Some(("default", [128, 128, 128, 255])), move |c| change(&a, |p| p.border = [c[0], c[1], c[2]]));
    color.set_margin_start(28);
    color.set_sensitive(now().own_border);
    own.bind_property("active", &color, "sensitive").build();
    b.append(&color);

    b.append(&heading("Checkerboard brightness"));
    b.append(&note("The squares that show where the picture is see-through."));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let slide = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.25, 1.0, 0.01);
    slide.set_hexpand(true);
    slide.set_value(now().checks);
    let number = gtk::SpinButton::with_range(0.25, 1.0, 0.01);
    number.set_digits(2);
    number.set_value(now().checks);
    let (a, n) = (app.clone(), number.clone());
    slide.connect_value_changed(move |s| {
        let v = (s.value() * 100.0).round() / 100.0;
        if (n.value() - v).abs() > 1e-9 {
            n.set_value(v);
        }
        change(&a, |p| p.checks = v);
    });
    let s = slide.clone();
    number.connect_value_changed(move |n| {
        if (s.value() - n.value()).abs() > 1e-9 {
            s.set_value(n.value());
        }
    });
    let s = slide.clone();
    let back = icons::button("undo", "Back to 0.75", move || s.set_value(CHECKS));
    back.add_css_class("back");
    row.append(&slide);
    row.append(&number);
    row.append(&back);
    b.append(&row);
    Page { name: "Canvas", icon: "page-canvas", body: b.upcast(), shown: None }
}

/// Settings > Tools' own controls, the toolbar's made again: they change what the toolbar is when
/// thrivePaint starts, and are kept as soon as they change.
struct Defaults {
    o: RefCell<Options>,
    after_pick: Cell<u8>,
    shows: RefCell<Vec<Box<dyn Fn(&Options)>>>,
    setting: Cell<bool>,
    /// Each control and when it is there: as on the toolbar, here when any tool would show it.
    seen: RefCell<Vec<(gtk::Widget, When)>>,
    /// Says when the toolbar was set.
    said: RefCell<Option<Box<dyn Fn()>>>,
}

impl Defaults {
    fn new() -> Rc<Defaults> {
        let (o, after_pick) = toolbar();
        let (shows, seen, said) = Default::default();
        Rc::new(Defaults { o: RefCell::new(o), after_pick: Cell::new(after_pick), shows, setting: Cell::new(false), seen, said })
    }

    /// Every control the way the settings are.
    fn put_right(&self) {
        let o = self.o.borrow().clone();
        self.setting.set(true);
        self.shows.borrow().iter().for_each(|f| f(&o));
        self.setting.set(false);
        self.places(&o);
    }

    fn places(&self, o: &Options) {
        for (w, when) in self.seen.borrow().iter() {
            w.set_visible(Tool::ALL.iter().any(|t| when(*t, o)));
        }
    }

    fn keep(&self) {
        TOOLBAR.set(Some(Start { o: self.o.borrow().clone(), after_pick: self.after_pick.get(), when: just_now() }));
        save_soon();
        if let Some(f) = self.said.borrow().as_ref() {
            f();
        }
    }
}

impl options::Holds for Defaults {
    fn change(&self, f: &dyn Fn(&mut Options)) {
        if self.setting.get() {
            return;
        }
        f(&mut self.o.borrow_mut());
        let o = self.o.borrow().clone();
        self.places(&o);
        self.keep();
    }
    fn show(&self, f: Box<dyn Fn(&Options)>) {
        self.shows.borrow_mut().push(f);
    }
    fn setting(&self) -> bool {
        self.setting.get()
    }
    fn used(&self) {}
    fn typed(&self, _: &gtk::SpinButton) {}
    fn after_pick(&self) -> u8 {
        self.after_pick.get()
    }
    fn set_after_pick(&self, v: u8) {
        if !self.setting.get() {
            self.after_pick.set(v);
            self.keep();
        }
    }
}

fn just_now() -> String {
    glib::DateTime::now_local().and_then(|d| d.format("%x %X")).map(|s| s.to_string()).unwrap_or_default()
}

thread_local! {
    static SAVING: Cell<bool> = const { Cell::new(false) };
}

/// Kept shortly: a slider being dragged changes it many times a second.
fn save_soon() {
    if !SAVING.replace(true) {
        glib::timeout_add_local_once(Duration::from_millis(300), || {
            SAVING.set(false);
            save();
        });
    }
}

fn tools_page(app: &Rc<App>) -> Page {
    let b = page();
    b.append(&note("The tool thrivePaint starts with, and what the toolbar's settings are when it starts. Change them here, or set the toolbar the way you want it and take it with Load from Toolbar."));
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let load = gtk::Button::with_label("Load from Toolbar");
    let reset = gtk::Button::with_label("Reset");
    reset.set_tooltip_text(Some("Back to thrivePaint's own: the Paintbrush, and the toolbar as it comes"));
    buttons.append(&load);
    buttons.append(&reset);
    b.append(&buttons);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&gtk::Label::new(Some("Default tool")));
    let names: Vec<&str> = Tool::ALL.iter().map(|t| t.label()).collect();
    let tool = gtk::DropDown::from_strings(&names);
    tool.set_selected(Tool::ALL.iter().position(|t| *t == now().start_tool).unwrap_or(0) as u32);
    let a = app.clone();
    tool.connect_selected_notify(move |d| {
        if let Some(t) = Tool::ALL.get(d.selected() as usize) {
            change(&a, |p| p.start_tool = *t);
        }
    });
    line.append(&tool);
    b.append(&line);
    let said = note("");
    let say = {
        let said = said.clone();
        move || {
            said.set_text(&TOOLBAR.with_borrow(|t| match t {
                Some(t) => format!("The toolbar starts as it was set on {}.", t.when),
                None => "The toolbar starts as it comes.".into(),
            }));
        }
    };
    say();
    b.append(&said);

    // The toolbar's own controls, in Paint.NET's groups.
    let d = Defaults::new();
    let groups: Vec<gtk::Box> = Group::ALL
        .iter()
        .map(|g| {
            let f = wrap::wrapping();
            f.set_margin_start(8);
            b.append(&heading(g.label()));
            b.append(&f);
            f
        })
        .collect();
    let h: options::H = d.clone();
    let d2 = d.clone();
    options::controls(&h, &Parts::new(), &move |g, w, when| {
        if let Some(i) = g.and_then(|g| Group::ALL.iter().position(|o| *o == g)) {
            groups[i].append(w);
            d2.seen.borrow_mut().push((w.clone(), when));
        }
    });
    d.put_right();
    *d.said.borrow_mut() = Some(Box::new(say.clone()));
    // The controls and what they change hold each other: let go with the window.
    let w = Rc::downgrade(&d);
    b.connect_destroy(move |_| {
        if let Some(d) = w.upgrade() {
            d.shows.borrow_mut().clear();
            d.seen.borrow_mut().clear();
            d.said.borrow_mut().take();
        }
    });
    b.append(&note("The colors aren't kept here, and the 3D tools always start as they come."));

    let (a, d2, s) = (app.clone(), d.clone(), say.clone());
    load.connect_clicked(move |_| {
        *d2.o.borrow_mut() = a.o.borrow().clone();
        d2.after_pick.set(a.after_pick.get());
        d2.put_right();
        d2.keep();
        s();
    });
    let t = tool.clone();
    reset.connect_clicked(move |_| {
        TOOLBAR.set(None);
        let mut p = now();
        p.start_tool = Tool::Paintbrush;
        NOW.set(p);
        save();
        t.set_selected(Tool::ALL.iter().position(|t| *t == Tool::Paintbrush).unwrap_or(0) as u32);
        *d.o.borrow_mut() = Options::default();
        d.after_pick.set(0);
        d.put_right();
        say();
    });
    Page { name: "Tools", icon: "Paintbrush", body: b.upcast(), shown: None }
}

fn pen_page(app: &Rc<App>) -> Page {
    let b = page();
    b.append(&check(app, "Pen pressure", |p| p.pen, |p, v| p.pen = v));
    b.append(&note("A pen pressed harder draws wider with the Paintbrush, the Eraser, the Clone Stamp and Recolor. Each has a button for it in the toolbar, next to its width, when a pen is there. Turn this off if a pen draws oddly."));
    let found = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.append(&found);
    let look = move || {
        while let Some(c) = found.first_child() {
            found.remove(&c);
        }
        let pens = pens();
        if pens.is_empty() && !PEN_SEEN.get() {
            found.append(&status("No pen or drawing tablet was found.", true));
        } else if pens.is_empty() {
            found.append(&status("A pen has drawn here.", false));
        }
        for p in pens {
            found.append(&status(&format!("Found: {p}"), false));
        }
    };
    look();
    Page { name: "Pen & Tablet", icon: "page-pen", body: b.upcast(), shown: Some(Box::new(look)) }
}

/// What GTK draws the window with, in words.
fn renderer(app: &App) -> String {
    let Some(r) = app.win.renderer() else { return "nothing yet".into() };
    let name = r.type_().name().to_string();
    let what = match name.as_str() {
        "GskNglRenderer" | "GskGLRenderer" => "the graphics card, with OpenGL",
        "GskVulkanRenderer" => "the graphics card, with Vulkan",
        "GskCairoRenderer" => "the processor (Cairo)",
        _ => "",
    };
    if what.is_empty() { name } else { format!("{what} ({name})") }
}

fn processor() -> String {
    let cpu = std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|t| {
        t.lines().find(|l| l.starts_with("model name") || l.starts_with("Model")).and_then(|l| l.split_once(':')).map(|(_, v)| v.trim().to_string())
    });
    let n = std::thread::available_parallelism().map_or(1, |n| n.get());
    format!("{}, {n} at once", cpu.unwrap_or_else(|| std::env::consts::ARCH.into()))
}

fn graphics_page(app: &Rc<App>) -> Page {
    let b = page();
    b.append(&check(app, "Use the graphics card to draw the window and the canvas", |p| p.card, |p, v| p.card = v));
    b.append(&note("Off, the processor draws everything: slower, but it gets round drawing faults that come from a graphics driver. It takes effect when thrivePaint next starts."));
    let now_drawn = status("", false);
    b.append(&now_drawn);
    b.append(&heading("Effects, adjustments and tools"));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&gtk::Label::new(Some("Worked out by")));
    b.append(&row);
    let using = status("", false);
    b.append(&using);
    b.append(&note(&format!(
        "On the graphics card: Bulge, Dents, Polar Inversion, Spherize, Tile Reflection, Twist and Waves, and Fragment, Motion, Radial and Zoom Blur. \
         Everything else always on the processor: {}.",
        processor()
    )));
    // What there is to choose from is asked of Vulkan beside the window: that can take a moment.
    let say = move |using: &gtk::Label| {
        let using = using.clone();
        glib::spawn_future_local(async move {
            let name = later(card::name).await.ok().flatten();
            using.set_text(&format!("Now by {}.", name.unwrap_or_else(|| "the processor".into())));
        });
    };
    say(&using);
    glib::spawn_future_local(async move {
        let cards = later(card::cards).await.unwrap_or_default();
        let mut names = vec!["The fastest graphics card".to_string()];
        names.extend(cards.iter().cloned());
        names.push("The processor".into());
        let strs: Vec<&str> = names.iter().map(String::as_str).collect();
        let pick = gtk::DropDown::from_strings(&strs);
        let at = match EFFECTS.with_borrow(|e| e.clone()) {
            Device::Best => 0,
            Device::Card(n) => cards.iter().position(|c| *c == n).map_or(0, |i| i + 1),
            Device::Processor => names.len() - 1,
        };
        pick.set_selected(at as u32);
        pick.connect_selected_notify(move |p| {
            let i = p.selected() as usize;
            set_effects(match i {
                0 => Device::Best,
                _ if i <= cards.len() => Device::Card(cards[i - 1].clone()),
                _ => Device::Processor,
            });
            save();
            say(&using);
        });
        row.append(&pick);
    });
    let a = app.clone();
    let look = move || {
        let mut text = format!("Drawn now by {}.", renderer(&a));
        if now().card != AT_START.get().card {
            text.push_str(" That changes when thrivePaint next starts.");
        } else if std::env::var_os("GSK_RENDERER").is_some() && now().card {
            text.push_str(" GSK_RENDERER decides it.");
        }
        now_drawn.set_text(&text);
    };
    look();
    Page { name: "Graphics", icon: "page-graphics", body: b.upcast(), shown: Some(Box::new(look)) }
}

fn color_page() -> Page {
    let b = page();
    b.append(&heading("Status"));
    for line in [
        "thrivePaint shows pictures in sRGB. Colors look right when the screen shows sRGB too.",
        "A picture with a color profile of its own (Image > Color Profile) is shown converted to sRGB; its pixels stay as they are.",
        "HDR pictures are brought down to the colors of an ordinary screen when they are opened.",
        "The screen's own color profile and HDR on the screen aren't used.",
    ] {
        b.append(&note(line));
    }
    Page { name: "Color Management", icon: "page-color", body: b.upcast(), shown: None }
}

fn span(d: Duration) -> String {
    let s = d.as_secs();
    let (days, h, m, sec) = (s / 86400, s / 3600 % 24, s / 60 % 60, d.as_secs_f64() % 60.0);
    if days > 0 {
        format!("{days}d {h}h {m}m {sec:.0}s")
    } else if h > 0 {
        format!("{h}h {m}m {sec:.0}s")
    } else {
        format!("{m}m {sec:.3}s")
    }
}

fn os_line(file: &str, key: &str) -> Option<String> {
    std::fs::read_to_string(file).ok()?.lines().find_map(|l| l.strip_prefix(key).map(|v| v.trim().trim_matches('"').to_string()))
}

/// Everything the Diagnostics page lists.
fn diagnostics(app: &App) -> Vec<(&'static str, String)> {
    let p = now();
    let yes = |b: bool| if b { "True" } else { "False" }.to_string();
    let uptime = std::fs::read_to_string("/proc/uptime").ok().and_then(|t| t.split(' ').next()?.parse::<f64>().ok()).map(|s| span(Duration::from_secs_f64(s)));
    let kb = |file: &str, key: &str| os_line(file, key).and_then(|v| v.split(' ').next()?.parse::<u64>().ok()).map(|k| format!("{:.1} GB", k as f64 / 1048576.0));
    let display = gdk::Display::default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let kind = display.as_ref().map_or("", |d| if d.type_().name().contains("Wayland") { "Wayland" } else if d.type_().name().contains("X11") { "X11" } else { "" });
    let pens = pens();
    vec![
        ("Application", format!("thrivePaint {}", env!("CARGO_PKG_VERSION"))),
        ("Current date and time", glib::DateTime::now_local().and_then(|d| d.format("%x %X")).map(|s| s.to_string()).unwrap_or_default()),
        ("System uptime", uptime.unwrap_or_default()),
        ("Process uptime", STARTED.get().map(|s| span(s.elapsed())).unwrap_or_default()),
        ("Start-up time", SHOWN_AFTER.get().map(|d| format!("{} ms", d.as_millis())).unwrap_or_default()),
        ("Operating system", os_line("/etc/os-release", "PRETTY_NAME=").unwrap_or_default()),
        ("Desktop", [desktop.as_str(), kind].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ")),
        ("Processor", processor()),
        ("Memory", kb("/proc/meminfo", "MemTotal:").unwrap_or_default()),
        ("Memory used", kb("/proc/self/status", "VmRSS:").unwrap_or_default()),
        ("Language", glib::language_names().first().map(|s| s.to_string()).unwrap_or_default()),
        ("UI scaling", format!("{:.2}x", app.win.surface().map_or(1.0, |s| s.scale()))),
        ("GTK", format!("{}.{}.{}", gtk::major_version(), gtk::minor_version(), gtk::micro_version())),
        ("Drawn by", renderer(app)),
        ("Pens and tablets", if pens.is_empty() { "None".into() } else { pens.join(", ") }),
        ("Pictures open", app.pics.borrow().len().to_string()),
        ("Animations", yes(p.animations)),
        ("Translucent windows", yes(p.translucent)),
        ("Overscroll", yes(p.overscroll)),
        ("Auto-scroll", yes(p.auto_scroll)),
        ("Nearest layer after hiding", yes(p.nearest_layer)),
        ("Canvas shadow", yes(p.shadow)),
        ("Canvas border", if p.own_border { format!("{}, {}, {}", p.border[0], p.border[1], p.border[2]) } else { "thrive's".into() }),
        ("Checkerboard brightness", format!("{:.2}", p.checks)),
        ("Pen pressure", yes(p.pen)),
        ("Graphics card", yes(p.card)),
        (
            "Effects worked out by",
            match card::in_use() {
                Some(Some(name)) => name,
                Some(None) => "the processor".into(),
                None => "not asked yet".into(),
            },
        ),
        ("Settings file", file().display().to_string()),
    ]
}

fn diagnostics_page(app: &Rc<App>) -> Page {
    let b = page();
    let grid = gtk::Grid::builder().column_spacing(24).row_spacing(2).css_classes(["mono"]).build();
    let scroll = gtk::ScrolledWindow::builder().child(&grid).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).min_content_height(200).build();
    b.append(&gtk::Frame::builder().child(&scroll).build());
    let copy = gtk::Button::with_label("Copy to Clipboard");
    copy.set_halign(gtk::Align::Start);
    b.append(&copy);
    let text = Rc::new(RefCell::new(String::new()));
    let (a, t) = (app.clone(), text.clone());
    let look = move || {
        while let Some(c) = grid.first_child() {
            grid.remove(&c);
        }
        let lines = diagnostics(&a);
        let mut all = String::new();
        for (i, (k, v)) in lines.iter().enumerate() {
            grid.attach(&gtk::Label::builder().label(*k).xalign(0.0).css_classes(["dim"]).build(), 0, i as i32, 1, 1);
            grid.attach(&gtk::Label::builder().label(v).xalign(0.0).wrap(true).build(), 1, i as i32, 1, 1);
            all.push_str(&format!("{k:<28}{v}\n"));
        }
        t.replace(all);
    };
    copy.connect_clicked(move |b| b.clipboard().set_text(&text.borrow()));
    Page { name: "Diagnostics", icon: "page-diagnostics", body: b.upcast(), shown: Some(Box::new(look)) }
}
