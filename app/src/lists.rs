//! What is in the History and Layers windows, and the strip of open pictures at the top.

use crate::{app::{menu_item, App, later}, icons, sheet::Sheet, view::Pic};
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc, sync::Arc};
use thrivepaint_core::document::Layer;

// ---- history ----

pub struct History {
    list: gtk::ListBox,
    scroll: gtk::ScrolledWindow,
    /// The picture and the steps the rows stand for.
    rows: RefCell<(usize, Vec<u64>)>,
}

fn list() -> (gtk::ListBox, gtk::ScrolledWindow) {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).css_classes(["rows"]).build();
    let scroll = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).width_request(204).build();
    (list, scroll)
}

/// Scrolls just far enough to show a row, once it has its place: two pictures from now.
fn bring_in(scroll: &gtk::ScrolledWindow, row: &gtk::ListBoxRow) {
    let left = Cell::new(2);
    let row = row.clone();
    scroll.add_tick_callback(move |scroll, _| {
        if left.replace(left.get() - 1) > 0 {
            return glib::ControlFlow::Continue;
        }
        if let Some(r) = row.parent().and_then(|list| row.compute_bounds(&list)) {
            scroll.vadjustment().clamp_page(r.y() as f64, (r.y() + r.height()) as f64);
        }
        glib::ControlFlow::Break
    });
}

impl History {
    pub fn new() -> History {
        let (list, scroll) = list();
        History { list, scroll, rows: RefCell::default() }
    }

    pub fn wire(app: &Rc<App>, body: &gtk::Box) {
        let me = &app.history;
        body.append(&me.scroll);
        let a = app.clone();
        me.list.connect_row_activated(move |_, row| {
            let Some(pic) = a.pic() else { return };
            let to = row.index() as usize;
            let at = pic.ed.borrow().history.at();
            // The step it is on already: go back and forth between it and the one before.
            pic.ed.borrow_mut().go_to(if to == at { to.saturating_sub(1) } else { to }, a.tool.get());
            a.show_settings();
            a.changed();
            a.canvas.sheet.grab_focus();
        });
        let bar = gtk::Box::builder().css_classes(["panel-bar"]).build();
        for (icon, tip, id) in [("first", "To the first step", "rewind"), ("undo", "Undo (Ctrl+Z)", "undo"), ("redo", "Redo (Ctrl+Y)", "redo"), ("last", "To the last step", "forward")] {
            bar.append(&app.command_button(icon, tip, id));
        }
        body.append(&bar);
    }

    pub fn show(&self, pic: Option<&Rc<Pic>>) {
        let Some(pic) = pic else {
            self.list.remove_all();
            *self.rows.borrow_mut() = (0, vec![]);
            return;
        };
        let ed = pic.ed.borrow();
        let steps = ed.history.steps();
        let mut rows = self.rows.borrow_mut();
        let key = Rc::as_ptr(pic) as usize;
        // Keep the rows that are still right; usually all but the last one or two.
        let same = if rows.0 == key { rows.1.iter().zip(steps).take_while(|(a, b)| **a == b.id).count() } else { 0 };
        if rows.0 == key && same == 0 && !rows.1.is_empty() || rows.0 != key {
            self.list.remove_all();
            rows.1.clear();
        }
        while rows.1.len() > same {
            rows.1.pop();
            if let Some(r) = self.list.row_at_index(rows.1.len() as i32) {
                self.list.remove(&r);
            }
        }
        for s in &steps[same..] {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 7);
            line.append(&icons::icon(s.name, 16));
            line.append(&gtk::Label::builder().label(s.name).halign(gtk::Align::Start).ellipsize(gtk::pango::EllipsizeMode::End).build());
            self.list.append(&gtk::ListBoxRow::builder().child(&line).focusable(false).build());
            rows.1.push(s.id);
        }
        rows.0 = key;
        // A cut is an erased selection under another name.
        let at = ed.history.at();
        for i in 0..steps.len() {
            if let Some(r) = self.list.row_at_index(i as i32) {
                if i > at { r.add_css_class("undone") } else { r.remove_css_class("undone") }
                if i == at {
                    self.list.select_row(Some(&r));
                    bring_in(&self.scroll, &r);
                }
            }
        }
    }
}

// ---- layers ----

struct LayerRow {
    row: gtk::ListBoxRow,
    thumb: Sheet,
    name: gtk::Label,
    /// Says that it still is a 3D model.
    model: Sheet,
    seen: gtk::CheckButton,
    of: RefCell<Option<Arc<Layer>>>,
}

pub struct Layers {
    list: gtk::ListBox,
    scroll: gtk::ScrolledWindow,
    /// From the bottom layer up; the list shows them the other way round.
    rows: RefCell<Vec<Rc<LayerRow>>>,
    of: Cell<usize>,
    setting: Cell<bool>,
    drawing: Cell<bool>,
}

fn thumb_sheet(w: i32, h: i32) -> Sheet {
    let t = Sheet::new(w, h);
    t.add_css_class("thumb");
    t
}

pub fn draw_thumb(sheet: &Sheet, t: Option<gdk::Texture>) {
    sheet.on_draw(move |_, s, w, h| {
        let Some(t) = &t else { return };
        let k = (w / t.width() as f32).min(h / t.height() as f32);
        let (tw, th) = ((t.width() as f32 * k).max(1.0), (t.height() as f32 * k).max(1.0));
        let r = graphene::Rect::new(((w - tw) / 2.0).round(), ((h - th) / 2.0).round(), tw.round().max(1.0), th.round().max(1.0));
        s.append_color(&gdk::RGBA::WHITE, &r);
        s.push_clip(&r);
        for j in 0..(h / 4.0) as i32 + 1 {
            for i in (j % 2..(w / 4.0) as i32 + 1).step_by(2) {
                s.append_color(&gdk::RGBA::new(0.82, 0.82, 0.82, 1.0), &graphene::Rect::new(r.x() + i as f32 * 4.0, r.y() + j as f32 * 4.0, 4.0, 4.0));
            }
        }
        s.pop();
        s.append_scaled_texture(t, gsk::ScalingFilter::Linear, &r);
        s.append_border(&gsk::RoundedRect::from_rect(r, 0.0), &[1.0; 4], &[gdk::RGBA::new(0.35, 0.35, 0.35, 1.0); 4]);
    });
}

impl Layers {
    pub fn new() -> Layers {
        let (list, scroll) = list();
        Layers { list, scroll, rows: RefCell::default(), of: Cell::new(0), setting: Cell::new(false), drawing: Cell::new(false) }
    }

    pub fn wire(app: &Rc<App>, body: &gtk::Box) {
        let me = &app.layers;
        me.list.set_activate_on_single_click(false);
        body.append(&me.scroll);
        let a = app.clone();
        me.list.connect_row_selected(move |_, row| {
            let (Some(pic), Some(row), false) = (a.pic(), row, a.layers.setting.get()) else { return };
            let n = pic.ed.borrow().doc.layers.len();
            pic.ed.borrow_mut().set_active(n - 1 - (row.index() as usize).min(n - 1));
            a.changed();
        });
        let a = app.clone();
        me.list.connect_row_activated(move |_, _| a.run("layer-properties"));
        let bar = gtk::Box::builder().css_classes(["panel-bar"]).build();
        for (icon, tip, id) in [
            ("add", "Add a layer (Ctrl+Shift+N)", "layer-add"),
            ("delete", "Delete the layer (Ctrl+Shift+Delete)", "layer-delete"),
            ("copy", "Duplicate the layer (Ctrl+Shift+D)", "layer-duplicate"),
            ("merge", "Merge with the layer below (Ctrl+M)", "layer-merge"),
            ("up", "Move the layer up (with Ctrl: to the top)", "layer-up"),
            ("down", "Move the layer down (with Ctrl: to the bottom)", "layer-down"),
            ("properties", "Layer properties (F4)", "layer-properties"),
        ] {
            bar.append(&app.command_button(icon, tip, id));
        }
        body.append(&bar);
    }

    fn row(app: &Rc<App>, i: usize) -> Rc<LayerRow> {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        let thumb = thumb_sheet(44, 36);
        let name = gtk::Label::builder().halign(gtk::Align::Start).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let seen = gtk::CheckButton::builder().focus_on_click(false).tooltip_text("Show this layer").build();
        line.append(&thumb);
        let model = icons::icon("3D Model", 16);
        line.append(&name);
        line.append(&model);
        line.append(&seen);
        let row = gtk::ListBoxRow::builder().child(&line).focusable(false).build();
        let a = app.clone();
        seen.connect_toggled(move |b| {
            if let (Some(pic), false) = (a.pic(), a.layers.setting.get()) {
                let on = b.is_active();
                let mut ed = pic.ed.borrow_mut();
                ed.set_layer(i, if on { "Show Layer" } else { "Hide Layer" }, |l| l.visible = on);
                // The nearest that shows instead, as in Paint.NET: the one below when both are as near.
                if !on && i == ed.doc.active && crate::settings::now().nearest_layer {
                    let shows = |j: usize| ed.doc.layers.get(j).is_some_and(|l| l.visible);
                    let n = ed.doc.layers.len();
                    if let Some(j) = (1..n).flat_map(|d| [i.checked_sub(d), Some(i + d)]).flatten().find(|j| shows(*j)) {
                        ed.set_active(j);
                    }
                }
                drop(ed);
                a.changed();
            }
        });
        // Dragging a row onto another puts the layer there.
        let from = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).build();
        let t = thumb.clone();
        from.connect_prepare(move |s, _, _| {
            s.set_icon(Some(&gtk::WidgetPaintable::new(Some(&t))), 10, 10);
            Some(gdk::ContentProvider::for_value(&format!("thrivepaint-layer:{i}").to_value()))
        });
        row.add_controller(from);
        let to = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::MOVE);
        let a = app.clone();
        to.connect_drop(move |_, v, _, _| {
            let from = v.get::<String>().ok().and_then(|t| t.strip_prefix("thrivepaint-layer:")?.parse().ok());
            let (Some(from), Some(pic)) = (from, a.pic()) else { return false };
            pic.ed.borrow_mut().move_layer(from, i);
            // Not while the row that was dropped on is still at it.
            let a = a.clone();
            glib::idle_add_local_once(move || a.changed());
            true
        });
        row.add_controller(to);
        Rc::new(LayerRow { row, thumb, name, model, seen, of: RefCell::default() })
    }

    pub fn show(&self, app: &Rc<App>, pic: Option<&Rc<Pic>>) {
        self.setting.set(true);
        let key = pic.map_or(0, |p| Rc::as_ptr(p) as usize);
        let n = pic.map_or(0, |p| p.ed.borrow().doc.layers.len());
        let mut rows = self.rows.borrow_mut();
        let other = self.of.replace(key) != key;
        if other || n < rows.len() {
            self.list.remove_all();
            rows.clear();
        }
        while rows.len() < n {
            let r = Layers::row(app, rows.len());
            self.list.prepend(&r.row);
            rows.push(r);
        }
        if let Some(pic) = pic {
            let ed = pic.ed.borrow();
            for (r, l) in rows.iter().zip(&ed.doc.layers) {
                r.name.set_label(&l.name);
                r.seen.set_active(l.visible);
                let model = l.figure().is_some();
                r.model.set_visible(model);
                let more = if model { "\nA 3D model: the 3D Model tool (3) turns it" } else { "" };
                r.row.set_tooltip_text(Some(&format!("{}\n{}, opacity {}{more}", l.name, l.mode.label(), l.opacity)));
            }
            if let Some(r) = rows.get(ed.doc.active) {
                let moved = !r.row.is_selected();
                self.list.select_row(Some(&r.row));
                if moved {
                    bring_in(&self.scroll, &r.row);
                }
            }
        }
        self.setting.set(false);
    }

    /// Draws the small pictures that are out of date, away from the window's own work.
    pub fn thumbs(app: &Rc<App>) {
        let me = &app.layers;
        let Some(pic) = app.pic() else { return };
        if me.drawing.replace(true) {
            return;
        }
        let a = app.clone();
        glib::spawn_future_local(async move {
            loop {
                // One at a time, so that what is on screen now never waits long.
                let next = {
                    let ed = pic.ed.borrow();
                    let rows = a.layers.rows.borrow();
                    let same = |r: &LayerRow, l: &Arc<Layer>| r.of.borrow().as_ref().is_some_and(|o| Arc::ptr_eq(o, l) || o.px.changed_from(&l.px).is_empty() && (o.px.w, o.px.h) == (l.px.w, l.px.h));
                    if !a.pic().is_some_and(|p| Rc::ptr_eq(&p, &pic)) {
                        None
                    } else {
                        rows.iter().zip(&ed.doc.layers).enumerate().find(|(_, (r, l))| !same(r, l)).map(|(i, (r, l))| (i, r.clone(), l.clone(), ed.doc.clone()))
                    }
                };
                let Some((i, row, layer, doc)) = next else { break };
                if let Ok((w, h, px)) = later(move || doc.thumb(Some(i), 88)).await {
                    draw_thumb(&row.thumb, Some(icons::texture(w, h, &px)));
                }
                row.of.replace(Some(layer));
            }
            a.layers.drawing.set(false);
            if a.pic().is_some_and(|p| !Rc::ptr_eq(&p, &pic)) {
                Layers::thumbs(&a);
            }
        });
    }
}

// ---- open pictures ----

struct Tab {
    of: Rc<Pic>,
    all: gtk::Overlay,
    button: gtk::Button,
    thumb: Sheet,
    star: gtk::Label,
}

pub struct Strip {
    pub scroll: gtk::ScrolledWindow,
    line: gtk::Box,
    tabs: RefCell<Vec<Tab>>,
    busy: Cell<bool>,
}

impl Strip {
    pub fn new() -> Strip {
        let line = gtk::Box::builder().spacing(4).css_classes(["strip"]).build();
        let scroll = gtk::ScrolledWindow::builder().child(&line).vscrollbar_policy(gtk::PolicyType::Never).hexpand(true).build();
        Strip { scroll, line, tabs: RefCell::default(), busy: Cell::new(false) }
    }

    pub fn show(&self, app: &Rc<App>) {
        let pics = app.pics.borrow();
        let mut tabs = self.tabs.borrow_mut();
        if tabs.len() != pics.len() || tabs.iter().zip(pics.iter()).any(|(t, p)| !Rc::ptr_eq(&t.of, p)) {
            for t in tabs.drain(..) {
                self.line.remove(&t.all);
            }
            for p in pics.iter() {
                let thumb = thumb_sheet(60, 46);
                draw_thumb(&thumb, p.small.borrow().clone());
                let button = gtk::Button::builder().child(&thumb).css_classes(["flat", "tab"]).focus_on_click(false).build();
                let (a, me) = (app.clone(), p.clone());
                button.connect_clicked(move |_| a.go_to_pic(&me));
                let right = gtk::GestureClick::builder().button(3).build();
                let (a, me, at) = (app.clone(), p.clone(), button.downgrade());
                right.connect_pressed(move |_, _, _, _| {
                    a.go_to_pic(&me);
                    at.upgrade().iter().for_each(|b| tab_menu(&a, b));
                });
                button.add_controller(right);
                let all = gtk::Overlay::builder().child(&button).build();
                let star = gtk::Label::builder().label("●").css_classes(["unsaved"]).halign(gtk::Align::Start).valign(gtk::Align::Start).can_target(false).build();
                all.add_overlay(&star);
                let close = gtk::Button::builder().child(&icons::icon("close", 10)).css_classes(["tab-close"]).halign(gtk::Align::End).valign(gtk::Align::Start).focus_on_click(false).tooltip_text("Close (Ctrl+W)").build();
                let (a, me) = (app.clone(), p.clone());
                close.connect_clicked(move |_| a.close_pic(&me));
                all.add_overlay(&close);
                self.line.append(&all);
                tabs.push(Tab { of: p.clone(), all, button, thumb, star });
            }
        }
        let now = app.pic();
        for t in tabs.iter() {
            let on = now.as_ref().is_some_and(|p| Rc::ptr_eq(p, &t.of));
            if on { t.button.add_css_class("on") } else { t.button.remove_css_class("on") }
            let saved = t.of.is_saved();
            t.star.set_visible(!saved);
            let (w, h) = t.of.size();
            t.button.set_tooltip_text(Some(&format!("{}{}\n{w} × {h}", t.of.name(), if saved { "" } else { " (not saved)" })));
        }
    }

    /// The tab of the one being worked on.
    pub fn now(&self) -> Option<gtk::Button> {
        self.tabs.borrow().iter().find(|t| t.button.has_css_class("on")).map(|t| t.button.clone())
    }

    /// The small picture of the one being worked on, when it has changed.
    pub fn thumbs(app: &Rc<App>) {
        let me = &app.strip;
        let stale = |p: &Rc<Pic>| p.small_of.get() != p.ed.borrow().stamp;
        let Some(pic) = app.pics.borrow().iter().find(|p| stale(p)).cloned() else { return };
        if me.busy.replace(true) {
            return;
        }
        let a = app.clone();
        glib::spawn_future_local(async move {
            let (doc, stamp) = {
                let e = pic.ed.borrow();
                (e.doc.clone(), e.stamp)
            };
            if let Ok((w, h, px)) = later(move || doc.thumb(None, 120)).await {
                let t = icons::texture(w, h, &px);
                pic.small.replace(Some(t.clone()));
                // As the file is: the small picture in File > Open Recent.
                if pic.is_saved() {
                    if let Some(path) = pic.path.borrow().as_ref() {
                        a.recent.thumb(path, &t);
                    }
                }
                if let Some(tab) = a.strip.tabs.borrow().iter().find(|t| Rc::ptr_eq(&t.of, &pic)) {
                    draw_thumb(&tab.thumb, Some(t));
                }
            }
            pic.small_of.set(stamp);
            a.strip.busy.set(false);
            Strip::thumbs(&a);
        });
    }
}

/// What a right click on a picture's tab opens, or Alt+-: as in Paint.NET.
pub fn tab_menu(app: &Rc<App>, at: &gtk::Button) {
    let Some(p) = app.pic() else { return };
    let menu = gio::Menu::new();
    let part = |items: &[(&str, &str, &[&str])]| {
        let m = gio::Menu::new();
        items.iter().for_each(|(id, label, keys)| m.append_item(&menu_item(id, label, keys)));
        menu.append_section(None, &m);
    };
    part(&[("tab-name", &p.name(), &[])]);
    part(&[("copy-path", "Copy Path", &[]), ("open-folder", "Open Containing Folder", &[])]);
    part(&[("save", "Save", &["<Control>s"]), ("save-as", "Save As…", &["<Control><Shift>s"])]);
    part(&[("close", "Close", &["<Control>w"])]);
    let pop = gtk::PopoverMenu::from_model(Some(&menu));
    pop.set_parent(at);
    pop.set_has_arrow(false);
    pop.set_position(gtk::PositionType::Bottom);
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}
