//! The Colors window: the two colours, the wheel, the sliders and the palette.

use crate::{app::App, dialogs, icons, palettes, sheet::Sheet};
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc};
use thrivepaint_core::Px;

/// Hue in degrees, the other two from 0 to 1.
pub type Hsv = (f64, f64, f64);

pub fn hsv_of(p: Px) -> Hsv {
    let [r, g, b, _] = p.map(|v| v as f64 / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    let h = if d == 0.0 {
        0.0
    } else if hi == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if hi == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if hi == 0.0 { 0.0 } else { d / hi }, hi)
}

pub fn px_of_hsv((h, s, v): Hsv, a: u8) -> Px {
    let one = |n: f64| {
        let k = (n + h / 60.0) % 6.0;
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    [one(5.0), one(3.0), one(1.0), a]
}

fn rgba(p: Px) -> gdk::RGBA {
    let [r, g, b, a] = p.map(|v| v as f32 / 255.0);
    gdk::RGBA::new(r, g, b, a)
}

/// Black, white and greys on the left, then fourteen hues; each row is one strength of them.
pub fn palette() -> Vec<Px> {
    let rows = [(1.0, 1.0), (0.45, 1.0), (1.0, 0.75), (1.0, 0.5), (0.5, 0.65), (0.5, 0.4)];
    let greys = [[0u8, 110], [255, 190], [40, 150], [70, 170], [90, 210], [130, 235]];
    let hues = [0.0, 18.0, 34.0, 48.0, 60.0, 80.0, 120.0, 150.0, 180.0, 200.0, 222.0, 248.0, 280.0, 318.0];
    rows.iter()
        .zip(greys)
        .flat_map(|((s, v), g)| g.into_iter().map(|g| [g, g, g, 255]).chain(hues.iter().map(move |h| px_of_hsv((*h, *s, *v), 255))))
        .collect()
}

const CELL: f64 = 11.0;
const WHEEL: i32 = 152;

struct Slider {
    what: char,
    track: Sheet,
    number: gtk::SpinButton,
}

pub struct Colors {
    pub body: gtk::Box,
    pair: Sheet,
    wheel: Sheet,
    cells: Sheet,
    /// Around the palette: it blinks while a colour is being added.
    frame: gtk::Box,
    /// Add Color: the next swatch clicked becomes the colour being changed.
    add: gtk::ToggleButton,
    swatch: Sheet,
    menu: gtk::MenuButton,
    /// The saved palettes, as the menu lists them.
    saved: RefCell<Vec<std::path::PathBuf>>,
    more: gtk::ToggleButton,
    side: gtk::Box,
    sliders: Vec<Slider>,
    hex: gtk::Entry,
    /// What the wheel says: kept apart, as black has no hue and grey neither.
    hsv: Cell<Hsv>,
    setting: Cell<bool>,
    list: RefCell<Vec<Px>>,
}

impl Colors {
    pub fn new(body: &gtk::Box) -> Colors {
        let sliders = "RGBHSVA"
            .chars()
            .map(|what| {
                let top = match what {
                    'H' => 360.0,
                    'S' | 'V' => 100.0,
                    _ => 255.0,
                };
                Slider { what, track: Sheet::new(120, 16), number: gtk::SpinButton::builder().adjustment(&gtk::Adjustment::new(0.0, 0.0, top, 1.0, 10.0, 0.0)).width_chars(3).max_width_chars(3).css_classes(["small"]).build() }
            })
            .collect();
        Colors {
            body: body.clone(),
            pair: Sheet::new(54, 46),
            wheel: Sheet::new(WHEEL, WHEEL),
            cells: Sheet::new((CELL * 16.0) as i32 + 1, (CELL * 2.0) as i32 + 1),
            frame: gtk::Box::builder().css_classes(["palette"]).halign(gtk::Align::Start).build(),
            add: gtk::ToggleButton::builder().focus_on_click(false).css_classes(["flat", "tool", "add-color"]).tooltip_text("Add Color: click a swatch of the palette to put the color you are changing there").build(),
            swatch: Sheet::new(20, 20),
            menu: gtk::MenuButton::builder().child(&icons::icon("palette", 20)).always_show_arrow(true).has_frame(false).focus_on_click(false).css_classes(["flat", "palette-menu"]).tooltip_text("Palettes: save this one, load a saved one, or go back to the default").build(),
            saved: RefCell::new(Vec::new()),
            more: gtk::ToggleButton::builder().label("More ›").css_classes(["flat", "small-text"]).focus_on_click(false).valign(gtk::Align::Center).build(),
            side: gtk::Box::new(gtk::Orientation::Vertical, 3),
            sliders,
            hex: gtk::Entry::builder().max_length(9).width_chars(9).max_width_chars(9).css_classes(["small"]).tooltip_text("Red, green and blue as six digits (or eight, with the opacity)").build(),
            hsv: Cell::new((0.0, 0.0, 0.0)),
            setting: Cell::new(false),
            list: RefCell::new(palettes::last().unwrap_or_else(palette)),
        }
    }

    /// Shows the colour that is being changed, after something else changed it.
    pub fn show(&self, app: &App) {
        let px = app.color(!app.second_slot.get());
        if px_of_hsv(self.hsv.get(), px[3]) != px {
            let (h, s, v) = hsv_of(px);
            let was = self.hsv.get();
            // A grey keeps the hue the wheel had.
            self.hsv.set((if s == 0.0 { was.0 } else { h }, if v == 0.0 { was.1 } else { s }, v));
        }
        let (h, s, v) = self.hsv.get();
        self.setting.set(true);
        for one in &self.sliders {
            one.number.set_value(match one.what {
                'R' => px[0] as f64,
                'G' => px[1] as f64,
                'B' => px[2] as f64,
                'A' => px[3] as f64,
                'H' => h.round(),
                'S' => (s * 100.0).round(),
                _ => (v * 100.0).round(),
            });
            one.track.queue_draw();
        }
        if !self.hex.has_focus() {
            let [r, g, b, a] = px;
            self.hex.set_text(&if a == 255 { format!("{r:02X}{g:02X}{b:02X}") } else { format!("{r:02X}{g:02X}{b:02X}{a:02X}") });
        }
        self.setting.set(false);
        self.pair.queue_draw();
        self.wheel.queue_draw();
        self.swatch.queue_draw();
    }

    /// A new palette in the window, kept for the next time.
    fn put(&self, list: Vec<Px>) {
        palettes::keep(&list);
        self.list.replace(list);
        self.cells.queue_draw();
    }
}

fn read_hex(t: &str) -> Option<Px> {
    let t = t.trim().trim_start_matches('#');
    let n = u32::from_str_radix(t, 16).ok()?;
    match t.len() {
        6 => Some([(n >> 16) as u8, (n >> 8) as u8, n as u8, 255]),
        8 => Some(n.to_be_bytes()),
        _ => None,
    }
}

/// Where a press or drag on a small drawing lands, for either mouse button, and the keys held.
fn on_drag(app: &Rc<App>, w: &Sheet, f: impl Fn(f64, f64, u32, gdk::ModifierType) + 'static) {
    let g = gtk::GestureDrag::builder().button(0).build();
    let f = Rc::new(f);
    let f2 = f.clone();
    let a = app.clone();
    g.connect_drag_begin(move |g, x, y| {
        f2(x, y, g.current_button(), g.current_event_state());
        a.keys_to_canvas();
    });
    g.connect_drag_update(move |g, dx, dy| {
        if let Some((x, y)) = g.start_point() {
            f(x + dx, y + dy, g.current_button(), g.current_event_state());
        }
    });
    w.add_controller(g);
}

fn checks(s: &gtk::Snapshot, r: &graphene::Rect) {
    s.append_color(&gdk::RGBA::WHITE, r);
    s.push_clip(r);
    let n = 5.0;
    for j in 0..(r.height() / n).ceil() as i32 {
        for i in (j % 2..(r.width() / n).ceil() as i32).step_by(2) {
            s.append_color(&gdk::RGBA::new(0.8, 0.8, 0.8, 1.0), &graphene::Rect::new(r.x() + i as f32 * n, r.y() + j as f32 * n, n, n));
        }
    }
    s.pop();
}

pub fn wire(app: &Rc<App>) {
    let c = &app.colors;
    let left = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    top.append(&c.pair);
    let small = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let a = app.clone();
    small.append(&icons::button("swap", "Swap the two colors (X)", move || a.swap_colors()));
    let a = app.clone();
    small.append(&icons::button("reset", "Back to black and white", move || a.reset_colors()));
    top.append(&small);
    left.append(&top);
    c.wheel.set_halign(gtk::Align::Center);
    left.append(&c.wheel);
    // Add Color and the palettes, above the swatches.
    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    c.add.set_child(Some(&c.swatch));
    tools.append(&c.add);
    tools.append(&c.menu);
    left.append(&tools);
    c.frame.append(&c.cells);
    left.append(&c.frame);
    // At the bottom: that is the edge that stays put when the window grows.
    c.more.set_halign(gtk::Align::End);
    c.more.set_vexpand(true);
    c.more.set_valign(gtk::Align::End);
    left.append(&c.more);
    let all = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    all.append(&left);
    all.append(&c.side);
    c.body.append(&all);

    // The two colours: the one being changed has the green edge.
    let a = app.clone();
    c.pair.on_draw(move |_, s, _, _| {
        for second in [true, false] {
            let r = if second { graphene::Rect::new(20.0, 15.0, 32.0, 30.0) } else { graphene::Rect::new(1.0, 1.0, 32.0, 30.0) };
            let px = a.color(!second);
            checks(s, &r);
            s.append_color(&rgba(px), &r);
            let on = a.second_slot.get() == second;
            let edge = if on { icons::GREEN } else { gdk::RGBA::new(0.45, 0.45, 0.45, 1.0) };
            s.append_border(&gsk::RoundedRect::from_rect(r, 0.0), &[if on { 2.0 } else { 1.0 }; 4], &[edge; 4]);
        }
    });
    c.pair.set_tooltip_text(Some("Primary color (left mouse button) and secondary color (right mouse button). Click one to change it (C)"));
    let a = app.clone();
    on_drag(app, &c.pair, move |x, y, _, _| {
        a.second_slot.set(!(x < 33.0 && y < 31.0));
        a.colors.show(&a);
    });

    let a = app.clone();
    c.wheel.on_draw(move |_, s, w, _| {
        let r = w / 2.0;
        let all = graphene::Rect::new(0.0, 0.0, w, w);
        let mid = graphene::Point::new(r, r);
        let (h, sat, v) = a.colors.hsv.get();
        s.push_rounded_clip(&gsk::RoundedRect::from_rect(all, r));
        let stops: Vec<gsk::ColorStop> = (0..=12).map(|i| gsk::ColorStop::new(i as f32 / 12.0, rgba(px_of_hsv((360.0 - i as f64 * 30.0, 1.0, 1.0), 255)))).collect();
        s.append_conic_gradient(&all, &mid, 90.0, &stops);
        let white = [gsk::ColorStop::new(0.0, gdk::RGBA::WHITE), gsk::ColorStop::new(1.0, gdk::RGBA::WHITE.with_alpha(0.0))];
        s.append_radial_gradient(&all, &mid, r, r, 0.0, 1.0, &white);
        s.pop();
        let (sin, cos) = h.to_radians().sin_cos();
        let (x, y) = (r + (cos * sat) as f32 * r, r - (sin * sat) as f32 * r);
        let dot = |d: f32| gsk::RoundedRect::from_rect(graphene::Rect::new(x - d, y - d, d * 2.0, d * 2.0), d);
        s.push_rounded_clip(&dot(5.0));
        s.append_color(&rgba(px_of_hsv((h, sat, v), 255)), dot(5.0).bounds());
        s.pop();
        s.append_border(&dot(6.0), &[1.5; 4], &[gdk::RGBA::BLACK; 4]);
        s.append_border(&dot(4.5), &[1.0; 4], &[gdk::RGBA::WHITE; 4]);
    });
    let a = app.clone();
    on_drag(app, &c.wheel, move |x, y, button, keys| {
        let r = WHEEL as f64 / 2.0;
        let (dx, dy) = (x - r, r - y);
        let mut sat = (dx.hypot(dy) / r).min(1.0);
        if sat < 0.04 {
            sat = 0.0;
        }
        let first = !a.second_slot.get() == (button != 3);
        let was = a.color(first);
        // Black has nowhere to show a hue: picking one means the bright one.
        let v = hsv_of(was).2;
        let mut hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
        // As in Paint.NET: Ctrl changes only the hue, Alt only the saturation, Shift puts the hue in steps of 15°.
        let now = if button != 3 { a.colors.hsv.get() } else { hsv_of(was) };
        let held = |k| keys.contains(k);
        if held(gdk::ModifierType::SHIFT_MASK) {
            hue = (hue / 15.0).round() * 15.0 % 360.0;
        }
        if held(gdk::ModifierType::CONTROL_MASK) {
            sat = now.1;
        } else if held(gdk::ModifierType::ALT_MASK) {
            hue = now.0;
        }
        let hsv = (hue, sat, if v == 0.0 { 1.0 } else { v });
        if button != 3 {
            a.colors.hsv.set(hsv);
        }
        a.set_color(first, px_of_hsv(hsv, was[3]));
    });

    let a = app.clone();
    c.cells.on_draw(move |_, s, _, h| {
        for (i, px) in a.colors.list.borrow().iter().enumerate() {
            let (x, y) = ((i % 16) as f64 * CELL, (i / 16) as f64 * CELL);
            if y as f32 + 2.0 < h {
                s.append_color(&rgba(*px), &graphene::Rect::new(x as f32 + 1.0, y as f32 + 1.0, CELL as f32 - 1.0, CELL as f32 - 1.0));
            }
        }
    });
    c.cells.set_tooltip_text(Some("Left click for the primary color, right click for the secondary one"));
    // Its own drag, as a press that adds a colour does nothing else until it lets go.
    let g = gtk::GestureDrag::builder().button(0).build();
    let a = app.clone();
    let adding = Rc::new(Cell::new(false));
    let pick = Rc::new(move |x: f64, y: f64, button: u32, begin: bool| {
        let c = &a.colors;
        if begin {
            adding.set(c.add.is_active());
        }
        let (i, j) = ((x / CELL) as usize, (y / CELL) as usize);
        let at = j * 16 + i;
        let px = c.list.borrow().get(at).copied();
        let Some(px) = px.filter(|_| i < 16 && x >= 0.0 && y >= 0.0) else { return };
        if adding.get() {
            if begin {
                let mut list = c.list.borrow().clone();
                list[at] = a.color(!a.second_slot.get());
                c.put(list);
                c.add.set_active(false);
            }
            return;
        }
        let first = button != 3;
        a.set_color(first, [px[0], px[1], px[2], a.color(first)[3]]);
    });
    let (p, a) = (pick.clone(), app.clone());
    g.connect_drag_begin(move |g, x, y| {
        p(x, y, g.current_button(), true);
        a.keys_to_canvas();
    });
    g.connect_drag_update(move |g, dx, dy| {
        if let Some((x, y)) = g.start_point() {
            pick(x + dx, y + dy, g.current_button(), false);
        }
    });
    c.cells.add_controller(g);

    // The Add Color button: the colour being changed, with a plus.
    let a = app.clone();
    c.swatch.on_draw(move |_, s, w, h| {
        let r = graphene::Rect::new(2.0, 5.0, w - 7.0, h - 7.0);
        checks(s, &r);
        s.append_color(&rgba(a.color(!a.second_slot.get())), &r);
        s.append_border(&gsk::RoundedRect::from_rect(r, 0.0), &[1.0; 4], &[gdk::RGBA::new(0.45, 0.45, 0.45, 1.0); 4]);
        let plus = graphene::Rect::new(w - 9.0, 0.0, 9.0, 9.0);
        s.append_color(&gdk::RGBA::new(0.09, 0.09, 0.09, 1.0), &plus);
        s.append_color(&icons::GREEN, &graphene::Rect::new(w - 5.5, 1.0, 2.0, 7.0));
        s.append_color(&icons::GREEN, &graphene::Rect::new(w - 8.0, 3.5, 7.0, 2.0));
    });
    c.swatch.set_can_target(false);
    let a = app.clone();
    c.add.connect_toggled(move |b| {
        let c = &a.colors;
        c.frame.remove_css_class("blink");
        if !b.is_active() {
            return;
        }
        c.frame.add_css_class("blink");
        let f = c.frame.downgrade();
        let b = b.downgrade();
        glib::timeout_add_local(std::time::Duration::from_millis(450), move || {
            let (Some(f), Some(b)) = (f.upgrade(), b.upgrade()) else { return glib::ControlFlow::Break };
            if !b.is_active() {
                f.remove_css_class("blink");
                return glib::ControlFlow::Break;
            }
            if f.has_css_class("blink") {
                f.remove_css_class("blink");
            } else {
                f.add_css_class("blink");
            }
            glib::ControlFlow::Continue
        });
    });

    // The palette menu: made afresh each time it opens, as palettes can be put in the folder at any time.
    let acts = gio::SimpleActionGroup::new();
    let a = app.clone();
    let load = gio::SimpleAction::new("load", Some(glib::VariantTy::UINT32));
    load.connect_activate(move |_, v| {
        let Some(i) = v.and_then(|v| v.get::<u32>()) else { return };
        let path = a.colors.saved.borrow().get(i as usize).cloned();
        if let Some(list) = path.as_deref().and_then(palettes::open) {
            a.colors.put(list);
        }
    });
    acts.add_action(&load);
    let a = app.clone();
    let save = gio::SimpleAction::new("save", None);
    save.connect_activate(move |_, _| save_as(&a));
    acts.add_action(&save);
    let a = app.clone();
    let folder = gio::SimpleAction::new("folder", None);
    folder.connect_activate(move |_, _| {
        let path = palettes::folder();
        let _ = std::fs::create_dir_all(&path);
        gtk::FileLauncher::new(Some(&gio::File::for_path(&path))).launch(Some(&a.win), gio::Cancellable::NONE, |_| {});
    });
    acts.add_action(&folder);
    let a = app.clone();
    let reset = gio::SimpleAction::new("reset", None);
    reset.connect_activate(move |_, _| a.colors.put(palette()));
    acts.add_action(&reset);
    c.menu.insert_action_group("pal", Some(&acts));
    let pop = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
    pop.set_has_arrow(false);
    let a = app.clone();
    pop.connect_show(move |p| {
        let menu = gio::Menu::new();
        let saved = palettes::saved();
        let names = gio::Menu::new();
        for (i, (name, _)) in saved.iter().enumerate() {
            let item = gio::MenuItem::new(Some(&name.replace('_', "__")), None);
            item.set_action_and_target_value(Some("pal.load"), Some(&(i as u32).to_variant()));
            names.append_item(&item);
        }
        a.colors.saved.replace(saved.into_iter().map(|(_, p)| p).collect());
        menu.append_section(None, &names);
        let files = gio::Menu::new();
        files.append(Some("Save Current Palette As…"), Some("pal.save"));
        files.append(Some("Open Palettes Folder"), Some("pal.folder"));
        menu.append_section(None, &files);
        let back = gio::Menu::new();
        back.append(Some("Reset to Default Palette"), Some("pal.reset"));
        menu.append_section(None, &back);
        p.set_menu_model(Some(&menu));
    });
    c.menu.set_popover(Some(&pop));

    c.side.set_visible(false);
    for (i, one) in c.sliders.iter().enumerate() {
        if let Some(t) = match i {
            0 => Some("RGB"),
            3 => Some("HSV"),
            6 => Some("Opacity"),
            _ => None,
        } {
            c.side.append(&gtk::Label::builder().label(t).halign(gtk::Align::Start).css_classes(["dim", "small-text"]).build());
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&gtk::Label::builder().label(one.what.to_string()).width_chars(2).css_classes(["small-text"]).build());
        one.track.set_valign(gtk::Align::Center);
        row.append(&one.track);
        row.append(&one.number);
        c.side.append(&row);
        let what = one.what;
        let a = app.clone();
        one.track.on_draw(move |_, s, w, h| {
            let first = !a.second_slot.get();
            let (px, hsv) = (a.color(first), a.colors.hsv.get());
            let all = graphene::Rect::new(0.0, 2.0, w, h - 4.0);
            if what == 'A' {
                checks(s, &all);
            }
            let n = if what == 'H' { 12 } else { 1 };
            let stops: Vec<_> = (0..=n).map(|i| gsk::ColorStop::new(i as f32 / n as f32, rgba(changed(px, hsv, what, i as f64 / n as f64, true).0))).collect();
            s.append_linear_gradient(&all, &graphene::Point::new(0.0, 0.0), &graphene::Point::new(w, 0.0), &stops);
            let at = (w - 3.0) * share(px, hsv, what) as f32;
            let mark = graphene::Rect::new(at, 0.0, 3.0, h);
            s.append_color(&gdk::RGBA::BLACK, &mark);
            s.append_color(&gdk::RGBA::WHITE, &mark.inset_r(1.0, 1.0));
        });
        let a = app.clone();
        on_drag(app, &one.track, move |x, _, _, _| a.colors.set(&a, what, x / 120.0));
        let a = app.clone();
        one.number.connect_value_changed(move |n| a.colors.set(&a, what, n.value() / n.adjustment().upper()));
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(&gtk::Label::builder().label("Hex").css_classes(["small-text"]).build());
    row.append(&c.hex);
    c.side.append(&row);
    let a = app.clone();
    c.hex.connect_changed(move |e| {
        if let (false, Some(px)) = (a.colors.setting.get(), read_hex(&e.text())) {
            a.set_color(!a.second_slot.get(), px);
        }
    });
    let a = app.clone();
    c.hex.connect_activate(move |_| {
        a.canvas.sheet.grab_focus();
        a.colors.show(&a);
    });
    let a = app.clone();
    c.more.connect_toggled(move |b| {
        let c = &a.colors;
        c.side.set_visible(b.is_active());
        b.set_label(if b.is_active() { "‹ Less" } else { "More ›" });
        c.cells.resize_to((CELL * 16.0) as i32 + 1, (CELL * if b.is_active() { 6.0 } else { 2.0 }) as i32 + 1);
    });
}

/// Asks a name and saves the palette under it, in the palettes folder.
fn save_as(app: &Rc<App>) {
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    body.append(&gtk::Label::new(Some("Name:")));
    let name = gtk::Entry::builder().width_chars(26).activates_default(true).build();
    body.append(&name);
    let (win, yes, _) = dialogs::dialog(app, "Save Palette As", &body, "Save");
    yes.set_sensitive(false);
    name.connect_changed(glib::clone!(#[weak] yes, move |e| yes.set_sensitive(palettes::file_name(&e.text()).is_some())));
    let a = app.clone();
    yes.connect_clicked(glib::clone!(#[weak] win, #[weak] name, move |_| {
        let Some(n) = palettes::file_name(&name.text()) else { return };
        let a = a.clone();
        win.close();
        glib::spawn_future_local(async move {
            // The one there keeps its name: "mine" replaces "Mine" rather than going beside it.
            let there = palettes::saved().into_iter().find(|(m, _)| m.eq_ignore_ascii_case(&n)).map(|(m, _)| m);
            if there.is_some() && dialogs::ask(&a, &format!("A palette named “{n}” is there already."), "Replace it with this one?", &["Replace", "Cancel"]).await != 0 {
                return;
            }
            let list = a.colors.list.borrow().clone();
            if let Err(e) = palettes::save(&there.unwrap_or(n), &list) {
                dialogs::ask(&a, "The palette could not be saved.", &e.to_string(), &["OK"]).await;
            }
        });
    }));
    win.present();
}

/// Where a slider stands, from 0 to 1.
fn share(px: Px, (h, s, v): Hsv, what: char) -> f64 {
    match what {
        'R' => px[0] as f64 / 255.0,
        'G' => px[1] as f64 / 255.0,
        'B' => px[2] as f64 / 255.0,
        'A' => px[3] as f64 / 255.0,
        'H' => h / 360.0,
        'S' => s,
        _ => v,
    }
}

/// The colour with one of its sliders somewhere else. `plain` ignores the opacity, to show it.
fn changed(mut px: Px, mut hsv: Hsv, what: char, to: f64, plain: bool) -> (Px, Hsv) {
    let byte = (to * 255.0).round() as u8;
    if plain && what != 'A' {
        px[3] = 255;
    }
    if let Some(i) = "RGBA".find(what) {
        px[i] = byte;
        let (h, s, v) = hsv_of(px);
        return (px, if s == 0.0 { (hsv.0, 0.0, v) } else { (h, s, v) });
    }
    match what {
        'H' => hsv.0 = to * 360.0,
        'S' => hsv.1 = to,
        _ => hsv.2 = to,
    }
    (px_of_hsv(hsv, px[3]), hsv)
}

impl Colors {
    fn set(&self, app: &Rc<App>, what: char, to: f64) {
        if self.setting.get() {
            return;
        }
        let first = !app.second_slot.get();
        let (px, hsv) = changed(app.color(first), self.hsv.get(), what, to.clamp(0.0, 1.0), false);
        self.hsv.set(hsv);
        app.set_color(first, px);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for p in [[0, 0, 0, 255], [255, 255, 255, 9], [255, 0, 0, 255], [10, 200, 30, 255], [1, 2, 3, 4], [200, 100, 255, 255], [0, 0, 254, 255]] {
            assert_eq!(px_of_hsv(hsv_of(p), p[3]), p);
        }
        assert_eq!(px_of_hsv((360.0, 1.0, 1.0), 255), [255, 0, 0, 255]);
        assert_eq!((read_hex("#74EBAE"), read_hex("11223344"), read_hex("12")), (Some([0x74, 0xeb, 0xae, 255]), Some([0x11, 0x22, 0x33, 0x44]), None));
        assert_eq!(palette().len(), 96);
    }
}
