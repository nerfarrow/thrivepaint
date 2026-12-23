//! The windows of the Adjustments menu. Whatever is set in them shows on the picture at once;
//! OK makes it a step, Cancel takes it back.

use crate::{app::App, bars::spin, controls::*, icons, sheet::Sheet, trial::Trial};
use gtk::{gdk, glib, graphene, gsk, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc};
use thrivepaint_core::adjust::{Adjust, Curves, FINE, Histogram, Level, Points, STRAIGHT, curve};

// ---- sliders ----

/// A window of sliders; `make` says what their values mean.
fn sliders(app: &Rc<App>, title: &str, knobs: &[Knob], make: impl Fn(&[f64]) -> Adjust + 'static) {
    let Some(t) = Trial::adjustment(app) else { return };
    let all = column();
    let list: Rc<Vec<Slider>> = Rc::new(knobs.iter().map(slider).collect());
    for (k, s) in knobs.iter().zip(list.iter()) {
        if !k.name.is_empty() {
            all.append(&heading(k.name));
        }
        all.append(&s.row);
    }
    let show = Rc::new({
        let (t, levels) = (t.clone(), list.iter().map(|s| s.level.downgrade()).collect::<Vec<_>>());
        move || {
            if let Some(v) = levels.iter().map(|l| Some(l.upgrade()?.value())).collect::<Option<Vec<_>>>() {
                t.show(make(&v));
            }
        }
    });
    for s in list.iter() {
        let show = show.clone();
        s.level.connect_value_changed(move |_| show());
    }
    show();
    let win = t.window(title, &all, &[], {
        let list = list.clone();
        move || list.iter().for_each(|s| s.number.update())
    });
    win.present();
    first(&list[0].number);
}

/// The commands of the menu that ask something.
pub fn open(app: &Rc<App>, id: &str) {
    match id {
        "brightness" => sliders(app, "Brightness / Contrast", &[knob("Brightness", -100.0, 100.0, 0.0, ""), knob("Contrast", -100.0, 100.0, 0.0, "")], |v| Adjust::BrightnessContrast { brightness: v[0] as f32, contrast: v[1] as f32 }),
        "exposure" => sliders(app, "Exposure", &[knob("", -200.0, 200.0, 0.0, "light")], |v| Adjust::Exposure(v[0] as f32)),
        "highlights" => sliders(
            app,
            "Highlights / Shadows",
            &[
                knob("Highlights", -100.0, 100.0, 0.0, ""),
                knob("Shadows", -100.0, 100.0, 0.0, ""),
                knob("Clarity", -100.0, 100.0, 0.0, ""),
                // As far as it goes was read off where the manual's 4.85 stands; its home is under the knob there.
                Knob { digits: 2, ..knob("Radius", 0.0, 40.0, 5.0, "") },
            ],
            |v| Adjust::HighlightsShadows { highlights: v[0] as f32, shadows: v[1] as f32, clarity: v[2] as f32, radius: v[3] as f32 },
        ),
        "hue" => sliders(
            app,
            "Hue / Saturation",
            &[knob("Hue", -180.0, 180.0, 0.0, "hue"), knob("Saturation", 0.0, 200.0, 100.0, "vivid"), knob("Lightness", -100.0, 100.0, 0.0, "light")],
            |v| Adjust::HueSaturation { hue: v[0] as f32, saturation: v[1] as f32, lightness: v[2] as f32 },
        ),
        "sepia" => sliders(app, "Sepia", &[knob("Intensity", 0.0, 100.0, 50.0, "")], |v| Adjust::Sepia(v[0] as f32)),
        "temperature" => sliders(app, "Temperature / Tint", &[knob("Temperature", -100.0, 100.0, 0.0, "warm"), knob("Tint", -100.0, 100.0, 0.0, "tint")], |v| Adjust::TemperatureTint { temperature: v[0] as f32, tint: v[1] as f32 }),
        "posterize" => posterize(app),
        "levels" => levels(app),
        "curves" => curves(app),
        _ => {}
    }
}

fn posterize(app: &Rc<App>) {
    let Some(t) = Trial::adjustment(app) else { return };
    let all = column();
    let linked = gtk::CheckButton::builder().label("Linked").active(true).margin_top(6).build();
    let parts: Rc<Vec<(gtk::CheckButton, Slider)>> = Rc::new(["Red", "Green", "Blue", "Alpha"].map(|n| (gtk::CheckButton::builder().label(n).active(true).build(), slider(&knob("", 2.0, 64.0, 16.0, "")))).into());
    for (on, s) in parts.iter() {
        all.append(on);
        all.append(&s.row);
    }
    all.append(&linked);
    let show = Rc::new({
        let t = t.clone();
        glib::clone!(#[weak] parts, move || t.show(Adjust::Posterize(std::array::from_fn(|k| if parts[k].0.is_active() { parts[k].1.level.value() as u16 } else { 0 }))))
    });
    let follow = Rc::new({
        glib::clone!(#[weak] parts, #[weak] linked, move |v: f64| {
            if linked.is_active() {
                parts.iter().for_each(|p| p.1.level.set_value(v));
            }
        })
    });
    for (on, s) in parts.iter() {
        let (show, follow) = (show.clone(), follow.clone());
        s.level.connect_value_changed({
            let show = show.clone();
            move |l| {
                follow(l.value());
                show();
            }
        });
        on.connect_toggled(glib::clone!(#[weak(rename_to = row)] s.row, move |on| {
            row.set_sensitive(on.is_active());
            show();
        }));
    }
    linked.connect_toggled(glib::clone!(#[weak] parts, move |_| follow(parts[0].1.level.value())));
    show();
    let win = t.window("Posterize", &all, &[], {
        let parts = parts.clone();
        move || parts.iter().for_each(|p| p.1.number.update())
    });
    win.present();
    first(&parts[0].1.number);
}

const CHANNELS: [gdk::RGBA; 3] = [gdk::RGBA::new(1.0, 0.36, 0.36, 1.0), gdk::RGBA::new(0.33, 0.85, 0.45, 1.0), gdk::RGBA::new(0.42, 0.6, 1.0, 1.0)];

// ---- Levels ----

/// How tall 0 to 255 is there, and the room above and below it.
const TALL: f64 = 200.0;
const EDGE: f64 = 7.0;

fn height_of(v: f64) -> f64 {
    EDGE + TALL * (1.0 - v / 255.0)
}

/// The numbers that can be set: the brightest, the darkest, and how the middle leans.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    FromHi,
    FromLo,
    ToHi,
    ToLo,
    Gamma,
}

struct Levels {
    trial: Rc<Trial>,
    before: Histogram,
    now: RefCell<[Level; 3]>,
    on: [gtk::CheckButton; 3],
    /// In the order of `MARKS`.
    numbers: [gtk::SpinButton; 5],
    drawings: RefCell<Vec<Sheet>>,
    held: Cell<Option<Mark>>,
    setting: Cell<bool>,
}

const MARKS: [Mark; 5] = [Mark::FromHi, Mark::FromLo, Mark::ToHi, Mark::Gamma, Mark::ToLo];

/// Where the middle of the scale ends up.
fn middle(l: &Level) -> f64 {
    l.to.0 as f64 + (l.to.1 as f64 - l.to.0 as f64) * 0.5f64.powf(l.gamma as f64)
}

fn put(l: &mut Level, m: Mark, v: f64) {
    let b = v.round().clamp(0.0, 255.0) as u8;
    match m {
        Mark::FromHi => l.from.1 = b.max(l.from.0.saturating_add(1)),
        Mark::FromLo => l.from.0 = b.min(l.from.1 - 1),
        Mark::ToHi => l.to.1 = b.max(l.to.0.saturating_add(1)),
        Mark::ToLo => l.to.0 = b.min(l.to.1 - 1),
        Mark::Gamma => l.gamma = v.clamp(0.1, 10.0) as f32,
    }
}

/// The gamma that brings `share` of the scale to `to` of it.
fn gamma_for(share: f64, to: f64) -> f64 {
    (to.clamp(0.001, 0.999).ln() / share.clamp(0.001, 0.999).ln()).clamp(0.1, 10.0)
}

impl Levels {
    /// The channel whose numbers show: the first one that is on.
    fn lead(&self) -> Level {
        self.on.iter().position(|b| b.is_active()).map_or(Level::default(), |k| self.now.borrow()[k])
    }

    fn change(&self, f: impl Fn(usize, &mut Level)) {
        {
            let mut now = self.now.borrow_mut();
            for k in (0..3).filter(|k| self.on[*k].is_active()) {
                f(k, &mut now[k]);
            }
        }
        self.show();
    }

    fn show(&self) {
        let l = self.lead();
        self.setting.set(true);
        for (m, n) in MARKS.iter().zip(&self.numbers) {
            n.set_value(match m {
                Mark::FromHi => l.from.1 as f64,
                Mark::FromLo => l.from.0 as f64,
                Mark::ToHi => l.to.1 as f64,
                Mark::ToLo => l.to.0 as f64,
                Mark::Gamma => l.gamma as f64,
            });
            n.set_sensitive(self.on.iter().any(|b| b.is_active()));
        }
        self.setting.set(false);
        self.drawings.borrow().iter().for_each(|d| d.queue_draw());
        self.trial.show(Adjust::Levels(*self.now.borrow()));
    }

    /// The color a swatch has: one number of each channel.
    fn color(&self, m: Mark) -> [f32; 3] {
        let now = self.now.borrow();
        match m {
            Mark::FromHi => now.map(|l| l.from.1 as f32),
            Mark::FromLo => now.map(|l| l.from.0 as f32),
            Mark::ToHi => now.map(|l| l.to.1 as f32),
            Mark::ToLo => now.map(|l| l.to.0 as f32),
            Mark::Gamma => self.before.after(&now).mean(),
        }
    }

    fn set_color(&self, m: Mark, to: [f32; 3]) {
        let mean = self.before.mean();
        self.change(|k, l| {
            let v = to[k] as f64;
            if m != Mark::Gamma {
                return put(l, m, v);
            }
            // The average color becomes that one.
            let share = (mean[k] as f64 - l.from.0 as f64) / (l.from.1 as f64 - l.from.0 as f64);
            let wanted = (v - l.to.0 as f64) / (l.to.1 as f64 - l.to.0 as f64);
            put(l, m, gamma_for(share, wanted));
        });
    }
}

fn histogram(me: &Rc<Levels>, after: bool) -> Sheet {
    let sheet = Sheet::new(140, (TALL + EDGE * 2.0) as i32);
    sheet.set_tooltip_text(Some(if after { "How many pixels there are of each brightness, as it is now" } else { "How many pixels there are of each brightness, before" }));
    let m = Rc::downgrade(me);
    sheet.on_draw(move |_, s, w, h| {
        let Some(m) = m.upgrade() else { return };
        let hist = if after { m.before.after(&m.now.borrow()) } else { m.before.clone() };
        s.append_color(&rgba(0.08, 0.08, 0.08, 1.0), &rect(0.0, 0.0, w, h));
        // The longest bar is the longest one between black and white: a white page has no say.
        let inner = hist.0.iter().flat_map(|c| &c[1..255]).max().copied().unwrap_or(0);
        let top = if inner == 0 { hist.0.iter().flatten().max().copied().unwrap_or(0) } else { inner }.max(1) as f32;
        s.push_clip(&rect(0.0, 0.0, w, h));
        for (c, color) in hist.0.iter().zip(CHANNELS) {
            let bar = |v: usize| {
                // Levels leaves gaps between the bars: a little of the neighbours closes them.
                let near = |d: isize| c.get((v as isize + d) as usize).copied().unwrap_or(0) as f32;
                let n = if after { near(0).max((near(-1) + near(0) + near(1)) / 3.0).max((near(-2) + near(-1) + near(0) + near(1) + near(2)) / 5.0) } else { near(0) };
                let n = (n / top).min(1.0) * (w - 3.0);
                (if after { n } else { w - n }, height_of(v as f64) as f32)
            };
            let base = if after { 0.0 } else { w };
            let line = || (0..256).map(bar);
            let full = path([(base, height_of(0.0) as f32)].into_iter().chain(line()).chain([(base, height_of(255.0) as f32)]));
            full.close();
            s.append_fill(&full.to_path(), gsk::FillRule::Winding, &color.with_alpha(0.3));
            s.append_stroke(&path(line()).to_path(), &gsk::Stroke::new(1.0), &color.with_alpha(0.85));
        }
        s.pop();
    });
    me.drawings.borrow_mut().push(sheet.clone());
    sheet
}

/// The scale from black to white with its marks, to drag them up and down.
fn scale(me: &Rc<Levels>, out: bool) -> Sheet {
    let sheet = Sheet::new(32, (TALL + EDGE * 2.0) as i32);
    let places = move |l: &Level| -> Vec<(Mark, f64)> { if out { vec![(Mark::ToHi, l.to.1 as f64), (Mark::Gamma, middle(l)), (Mark::ToLo, l.to.0 as f64)] } else { vec![(Mark::FromHi, l.from.1 as f64), (Mark::FromLo, l.from.0 as f64)] } };
    let m = Rc::downgrade(me);
    sheet.on_draw(move |_, s, w, _| {
        let Some(m) = m.upgrade() else { return };
        let on = |k: usize| if m.on[k].is_active() { 1.0 } else { 0.0 };
        let bar = rect(8.0, EDGE as f32, w - 16.0, TALL as f32);
        s.append_linear_gradient(&bar, &graphene::Point::new(0.0, EDGE as f32), &graphene::Point::new(0.0, (EDGE + TALL) as f32), &[gsk::ColorStop::new(0.0, rgba(on(0), on(1), on(2), 1.0)), gsk::ColorStop::new(1.0, gdk::RGBA::BLACK)]);
        s.append_border(&gsk::RoundedRect::from_rect(bar, 0.0), &[1.0; 4], &[rgba(0.35, 0.35, 0.35, 1.0); 4]);
        for (mark, v) in places(&m.lead()) {
            let y = height_of(v) as f32;
            let color = if m.held.get() == Some(mark) { icons::GREEN } else { rgba(0.91, 0.9, 0.88, 1.0) };
            for (x, d) in [(0.5, 7.0), (w - 0.5, -7.0)] {
                let p = path([(x, y - 5.0), (x + d, y), (x, y + 5.0)]);
                p.close();
                s.append_fill(&p.to_path(), gsk::FillRule::Winding, &color);
            }
        }
    });
    let m = Rc::downgrade(me);
    on_drag(&sheet, move |_, y, _, begun| {
        let Some(m) = m.upgrade() else { return };
        let v = 255.0 * (1.0 - (y - EDGE) / TALL);
        if begun {
            // The nearest one. Where two stand on one spot it is the one that can go that way.
            let far = |p: &(Mark, f64)| (height_of(p.1) - y).abs();
            let mut near: Vec<_> = places(&m.lead());
            near.sort_by(|a, b| far(a).total_cmp(&far(b)));
            let alike = near.iter().take_while(|p| far(p) - far(&near[0]) < 0.5).map(|p| p.0);
            m.held.set(if v < near[0].1 { alike.last() } else { alike.into_iter().next() });
        }
        match m.held.get() {
            Some(Mark::Gamma) => m.change(|_, l| {
                let (lo, hi) = (l.to.0 as f64, l.to.1 as f64);
                put(l, Mark::Gamma, gamma_for(0.5, (v - lo) / (hi - lo)));
            }),
            Some(mark) => m.change(|_, l| put(l, mark, v)),
            None => {}
        }
    });
    let up = gtk::EventControllerLegacy::new();
    up.connect_event(glib::clone!(#[weak] me, #[upgrade_or] glib::Propagation::Proceed, move |g, e| {
        if matches!(e.event_type(), gdk::EventType::ButtonRelease | gdk::EventType::TouchEnd | gdk::EventType::TouchCancel) {
            me.held.set(None);
            g.widget().iter().for_each(|w| w.queue_draw());
        }
        glib::Propagation::Proceed
    }));
    sheet.add_controller(up);
    me.drawings.borrow_mut().push(sheet.clone());
    sheet
}

fn swatch(me: &Rc<Levels>, mark: Mark, tip: &str) -> Sheet {
    let sheet = Sheet::new(52, 18);
    sheet.set_tooltip_text(Some(&format!("{tip}: double-click to pick a color")));
    let m = Rc::downgrade(me);
    sheet.on_draw(move |_, s, w, h| {
        let Some(m) = m.upgrade() else { return };
        let all = rect(0.0, 0.0, w, h);
        let [r, g, b] = m.color(mark).map(|v| v / 255.0);
        s.append_color(&rgba(r, g, b, 1.0), &all);
        s.append_border(&gsk::RoundedRect::from_rect(all, 0.0), &[1.0; 4], &[rgba(0.4, 0.4, 0.4, 1.0); 4]);
    });
    let click = gtk::GestureClick::new();
    let m = Rc::downgrade(me);
    click.connect_released(move |g, n, _, _| {
        let Some(m) = m.upgrade() else { return };
        if n != 2 {
            return;
        }
        let win = g.widget().and_then(|w| w.root()).and_downcast::<gtk::Window>();
        glib::spawn_future_local(async move {
            let [r, g, b] = m.color(mark).map(|v| v / 255.0);
            let ask = gtk::ColorDialog::builder().title("Pick a color").modal(true).with_alpha(false).build();
            if let Ok(c) = ask.choose_rgba_future(win.as_ref(), Some(&rgba(r, g, b, 1.0))).await {
                m.set_color(mark, [c.red(), c.green(), c.blue()].map(|v| v * 255.0));
            }
        });
    });
    sheet.add_controller(click);
    me.drawings.borrow_mut().push(sheet.clone());
    sheet
}

fn levels(app: &Rc<App>) {
    let Some(trial) = Trial::adjustment(app) else { return };
    let Some(before) = trial.subject().map(|s| s.histogram()) else { return };
    let tips = ["What becomes white", "What becomes black", "How bright white is", "Gamma: below 1 is brighter", "How dark black is"];
    let numbers: [gtk::SpinButton; 5] = std::array::from_fn(|i| {
        let s = if MARKS[i] == Mark::Gamma { spin(0.1, 10.0, 1.0, tips[i]) } else { spin(0.0, 255.0, 0.0, tips[i]) };
        if MARKS[i] == Mark::Gamma {
            s.set_digits(2);
            s.adjustment().set_step_increment(0.05);
            s.adjustment().set_page_increment(0.25);
        }
        s.set_activates_default(true);
        s
    });
    let on = ["R", "G", "B"].map(|n| gtk::CheckButton::builder().label(n).active(true).build());
    let me = Rc::new(Levels { trial: trial.clone(), before, now: RefCell::new([Level::default(); 3]), on, numbers, drawings: RefCell::default(), held: Cell::new(None), setting: Cell::new(false) });

    for (i, n) in me.numbers.iter().enumerate() {
        n.connect_value_changed(glib::clone!(#[weak] me, move |n| {
            if !me.setting.get() {
                let v = n.value();
                me.change(|_, l| put(l, MARKS[i], v));
            }
        }));
    }
    for b in &me.on {
        b.connect_toggled(glib::clone!(#[weak] me, move |_| me.show()));
    }

    let [from_hi, from_lo, to_hi, gamma, to_lo] = &me.numbers;
    let stack = |parts: &[&gtk::Widget]| {
        let b = column();
        b.set_valign(gtk::Align::Fill);
        parts.iter().for_each(|p| b.append(*p));
        b
    };
    let gap = || gtk::Box::builder().vexpand(true).build();
    let (a, b) = (swatch(&me, Mark::FromHi, "What becomes white"), swatch(&me, Mark::FromLo, "What becomes black"));
    let left = stack(&[from_hi.upcast_ref(), a.upcast_ref(), gap().upcast_ref(), b.upcast_ref(), from_lo.upcast_ref()]);
    let (a, b, c) = (swatch(&me, Mark::ToHi, "What white becomes"), swatch(&me, Mark::Gamma, "The average color"), swatch(&me, Mark::ToLo, "What black becomes"));
    let right = stack(&[to_hi.upcast_ref(), a.upcast_ref(), gap().upcast_ref(), gamma.upcast_ref(), b.upcast_ref(), gap().upcast_ref(), c.upcast_ref(), to_lo.upcast_ref()]);
    let g = gtk::Grid::builder().row_spacing(6).column_spacing(10).build();
    let put_in = |x: i32, n: i32, title: &str, parts: &[&gtk::Widget]| {
        g.attach(&gtk::Label::builder().label(title).halign(gtk::Align::Center).css_classes(["dim"]).build(), x, 0, n, 1);
        parts.iter().enumerate().for_each(|(i, p)| g.attach(*p, x + i as i32, 1, 1, 1));
    };
    put_in(0, 1, "Input histogram", &[histogram(&me, false).upcast_ref()]);
    put_in(1, 2, "Input", &[left.upcast_ref(), scale(&me, false).upcast_ref()]);
    put_in(3, 2, "Output", &[scale(&me, true).upcast_ref(), right.upcast_ref()]);
    put_in(5, 1, "Output histogram", &[histogram(&me, true).upcast_ref()]);
    let line = gtk::Box::builder().spacing(16).halign(gtk::Align::Center).margin_top(4).build();
    me.on.iter().for_each(|b| line.append(b));
    g.attach(&line, 0, 2, 6, 1);

    let (auto, reset) = (gtk::Button::with_label("Auto"), gtk::Button::with_label("Reset"));
    auto.connect_clicked(glib::clone!(#[weak] me, move |_| {
        let to = me.before.auto();
        me.change(|k, l| *l = to[k]);
    }));
    reset.connect_clicked(glib::clone!(#[weak] me, move |_| {
        me.now.replace([Level::default(); 3]);
        me.show();
    }));
    me.show();
    let win = trial.window("Levels", &g, &[&auto, &reset], move || me.numbers.iter().for_each(|n| n.update()));
    on_ok(&win);
    win.present();
}

// ---- Curves ----

const GRAPH: f64 = 280.0;
/// How near to a point the mouse has to be to take hold of it.
const GRAB: f64 = 9.0;

struct Graph {
    trial: Rc<Trial>,
    /// Luminosity, red, green, blue.
    lines: RefCell<[Points; 4]>,
    rgb: Cell<bool>,
    on: [gtk::CheckButton; 3],
    sheet: Sheet,
    spot: gtk::Label,
    pointer: Cell<Option<(f64, f64)>>,
    /// The lines without the point that is being dragged, and which of them have it.
    held: RefCell<Option<([Points; 4], Vec<usize>)>>,
}

fn to_graph(p: (u8, u8)) -> (f64, f64) {
    (EDGE + p.0 as f64 / 255.0 * GRAPH, EDGE + (1.0 - p.1 as f64 / 255.0) * GRAPH)
}

fn from_graph(x: f64, y: f64) -> (u8, u8) {
    let one = |v: f64| ((v - EDGE) / GRAPH * 255.0).round().clamp(0.0, 255.0) as u8;
    (one(x), 255 - one(y))
}

/// Puts a point into a line. There is only ever one at each place across.
fn add(line: &mut Points, p: (u8, u8)) {
    line.retain(|q| q.0 != p.0);
    line.push(p);
    line.sort();
}

impl Graph {
    fn active(&self) -> Vec<usize> {
        if self.rgb.get() { (0..3).filter(|k| self.on[*k].is_active()).map(|k| k + 1).collect() } else { vec![0] }
    }

    fn show(&self) {
        let l = self.lines.borrow();
        self.trial.show(Adjust::Curves(if self.rgb.get() { Curves::Rgb([l[1].clone(), l[2].clone(), l[3].clone()]) } else { Curves::Luminosity(l[0].clone()) }));
        self.sheet.queue_draw();
    }

    /// The point under the mouse, on a line that can be changed.
    fn near(&self, x: f64, y: f64) -> Option<(u8, u8)> {
        let l = self.lines.borrow();
        let far = |p: (u8, u8)| {
            let (a, b) = to_graph(p);
            (a - x).hypot(b - y)
        };
        self.active().into_iter().flat_map(|k| l[k].iter().copied()).filter(|p| far(*p) <= GRAB).min_by(|a, b| far(*a).total_cmp(&far(*b)))
    }

    /// Takes hold of the point there, or of a new one; the right button takes one away.
    fn press(&self, x: f64, y: f64, button: u32) {
        let hit = self.near(x, y);
        let mut which = self.active();
        self.held.take();
        let mut l = self.lines.borrow_mut();
        if let Some(p) = hit {
            which.retain(|k| l[*k].contains(&p));
        }
        if button == 3 {
            if let Some(p) = hit {
                // Two make a line: those stay.
                which.into_iter().filter(|k| l[*k].len() > 2).collect::<Vec<_>>().into_iter().for_each(|k| l[k].retain(|q| *q != p));
            }
            return;
        }
        let mut rest = l.clone();
        which.iter().for_each(|k| rest[*k].retain(|q| Some(*q) != hit));
        drop(l);
        self.held.replace(Some((rest, which)));
        if hit.is_none() {
            self.drag(x, y);
        }
    }

    /// The point goes where the mouse is. Others it passes come back when it has gone by.
    fn drag(&self, x: f64, y: f64) {
        if let Some((rest, which)) = &*self.held.borrow() {
            let mut l = self.lines.borrow_mut();
            for k in which {
                l[*k] = rest[*k].clone();
                add(&mut l[*k], from_graph(x, y));
            }
        }
    }

    /// Says where the mouse is, or which point it is on.
    fn point(&self, at: Option<(f64, f64)>) {
        self.pointer.set(at);
        self.spot.set_text(&at.map_or(String::new(), |(x, y)| {
            let (a, b) = self.near(x, y).unwrap_or_else(|| from_graph(x, y));
            format!("({a}, {b})")
        }));
        self.sheet.queue_draw();
    }
}

fn curves(app: &Rc<App>) {
    let Some(trial) = Trial::adjustment(app) else { return };
    let side = (GRAPH + EDGE * 2.0) as i32;
    let me = Rc::new(Graph {
        trial: trial.clone(),
        lines: RefCell::new(std::array::from_fn(|_| STRAIGHT.to_vec())),
        rgb: Cell::new(false),
        on: ["Red", "Green", "Blue"].map(|n| gtk::CheckButton::builder().label(n).active(true).build()),
        sheet: Sheet::new(side, side),
        spot: gtk::Label::builder().halign(gtk::Align::End).hexpand(true).css_classes(["dim"]).build(),
        pointer: Cell::new(None),
        held: RefCell::default(),
    });
    let m = Rc::downgrade(&me);
    me.sheet.on_draw(move |_, s, _, _| {
        if let Some(m) = m.upgrade() {
            draw_graph(&m, s);
        }
    });
    let m = Rc::downgrade(&me);
    on_drag(&me.sheet, move |x, y, button, begun| {
        let Some(m) = m.upgrade() else { return };
        if begun { m.press(x, y, button) } else { m.drag(x, y) }
        m.point(Some((x, y)));
        m.show();
    });
    let moves = gtk::EventControllerMotion::new();
    moves.connect_motion(glib::clone!(#[weak] me, move |_, x, y| me.point(Some((x, y)))));
    moves.connect_leave(glib::clone!(#[weak] me, move |_| me.point(None)));
    me.sheet.add_controller(moves);

    let map = gtk::DropDown::from_strings(&["Luminosity", "RGB"]);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&gtk::Label::builder().label("Transfer map").build());
    line.append(&map);
    line.append(&me.spot);
    let checks = gtk::Box::builder().spacing(16).build();
    let alone = gtk::CheckButton::builder().label("Luminosity").active(true).sensitive(false).build();
    checks.append(&alone);
    for b in &me.on {
        b.set_visible(false);
        checks.append(b);
        b.connect_toggled(glib::clone!(#[weak] me, move |_| me.sheet.queue_draw()));
    }
    map.connect_selected_notify(glib::clone!(#[weak] me, move |d| {
        me.rgb.set(d.selected() == 1);
        me.on.iter().for_each(|b| b.set_visible(me.rgb.get()));
        alone.set_visible(!me.rgb.get());
        me.show();
    }));
    let all = gtk::Box::new(gtk::Orientation::Vertical, 8);
    all.append(&line);
    all.append(&me.sheet);
    all.append(&checks);
    all.append(&gtk::Label::builder().label("Click to add a point, drag it, right-click to remove it.").halign(gtk::Align::Start).css_classes(["dim", "small-text"]).build());

    let reset = gtk::Button::with_label("Reset");
    reset.connect_clicked(glib::clone!(#[weak] me, move |_| {
        me.lines.replace(std::array::from_fn(|_| STRAIGHT.to_vec()));
        me.show();
    }));
    me.show();
    let win = trial.window("Curves", &all, &[&reset], move || me.sheet.queue_draw());
    on_ok(&win);
    win.present();
}

fn draw_graph(m: &Graph, s: &gtk::Snapshot) {
    let (e, g) = (EDGE as f32, GRAPH as f32);
    s.append_color(&rgba(0.08, 0.08, 0.08, 1.0), &rect(e, e, g, g));
    let dashed = gsk::Stroke::new(1.0);
    dashed.set_dash(&[3.0, 3.0]);
    let faint = rgba(1.0, 1.0, 1.0, 0.2);
    for i in 1..4 {
        let at = e + g * i as f32 / 4.0;
        s.append_stroke(&path([(at, e), (at, e + g)]).to_path(), &dashed, &faint);
        s.append_stroke(&path([(e, at), (e + g, at)]).to_path(), &dashed, &faint);
    }
    s.append_stroke(&path([(e, e + g), (e + g, e)]).to_path(), &dashed, &faint);
    s.append_border(&gsk::RoundedRect::from_rect(rect(e, e, g, g), 0.0), &[1.0; 4], &[rgba(1.0, 1.0, 1.0, 0.3); 4]);
    let hot = m.pointer.get().and_then(|(x, y)| m.near(x, y));
    if let Some((x, y)) = m.pointer.get() {
        let (x, y) = ((x as f32).clamp(e, e + g), (y as f32).clamp(e, e + g));
        let thin = rgba(1.0, 1.0, 1.0, 0.35);
        s.append_color(&thin, &rect(x.floor(), e, 1.0, g));
        s.append_color(&thin, &rect(e, y.floor(), g, 1.0));
    }
    let active = m.active();
    let lines = m.lines.borrow();
    let shown = if m.rgb.get() { 1..4 } else { 0..1 };
    // The ones that can be changed go on top.
    let (idle, live): (Vec<usize>, Vec<usize>) = shown.partition(|k| !active.contains(k));
    for k in idle.into_iter().chain(live) {
        let on = active.contains(&k);
        let color = if k == 0 { rgba(0.91, 0.9, 0.88, 1.0) } else { CHANNELS[k - 1] };
        let c = curve(&lines[k]);
        let line = (0..=FINE).step_by(2).map(|i| (e + g * i as f32 / FINE as f32, e + g * (1.0 - c[i] / 255.0)));
        s.append_stroke(&path(line).to_path(), &gsk::Stroke::new(if on { 2.0 } else { 1.0 }), &color.with_alpha(if on { 1.0 } else { 0.7 }));
        for p in &lines[k] {
            let (x, y) = to_graph(*p);
            let r = if on { 4.5 } else { 2.5 };
            let dot = gsk::RoundedRect::from_rect(rect(x as f32 - r, y as f32 - r, r * 2.0, r * 2.0), r);
            s.push_rounded_clip(&dot);
            s.append_color(&if on && hot == Some(*p) { icons::GREEN } else { color }, dot.bounds());
            s.pop();
        }
    }
}

/// The ones that ask nothing.
pub fn at_once(id: &str) -> Option<Adjust> {
    Some(match id {
        "auto-level" => Adjust::AutoLevel,
        "black-white" => Adjust::BlackAndWhite,
        "invert-alpha" => Adjust::InvertAlpha,
        "invert-colors" => Adjust::InvertColors,
        _ => return None,
    })
}
