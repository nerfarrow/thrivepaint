//! 3D models on the canvas: their settings in the options row, reading them beside the window,
//! and drawing them again while a hand turns them.

use crate::{app::{App, later}, bars::*, carving, dialogs, icons, io, options::{self, number, pick, switch}, sculpting, view::Pic};
use gtk::{glib, pango, prelude::*};
use std::{cell::{Cell, RefCell}, path::{Path, PathBuf}, rc::Rc, sync::{Arc, Weak}, time::{Duration, Instant}};
use thrivepaint_core::{
    document::{Document, Layer},
    editor::{Editor, Tool},
    ops,
    effect::Stop,
    model::{self, figure::GRAY, see::VIEWS, Detail, Figure, Looks, Solid, Up},
};

/// How large a picture is that a model is opened as.
const SIZE: (u32, u32) = (1600, 1200);
/// So long after the last change it is drawn finely.
const REST: Duration = Duration::from_millis(140);
pub const UPS: [(&str, Up); 2] = [("Z (printing, construction)", Up::Z), ("Y (games, film)", Up::Y)];
const TURNS: [(&str, f64, &str); 3] = [("Turn", 180.0, "Round the axis that goes up, in degrees"), ("Tilt", 90.0, "From above (90) or from below (-90)"), ("Roll", 180.0, "Over onto its side")];

pub struct Bar {
    /// All there is to set. Only there while there is a model to set it for.
    held: gtk::Box,
    view: gtk::Label,
    views: Vec<gtk::Button>,
    turns: Vec<gtk::SpinButton>,
    up: gtk::DropDown,
    part: gtk::DropDown,
    own: gtk::DropDown,
    about: gtk::Label,
    /// How far a fill goes on a model.
    edges: gtk::Box,
    /// Whose parts are in the list.
    of: RefCell<Weak<Solid>>,
    /// The controls are being put right, not used.
    setting: Cell<bool>,
    /// What there is to say about a file, at the bottom of the canvas.
    notes: gtk::Box,
    reading: RefCell<Vec<Arc<Stop>>>,
    drawing: Cell<bool>,
    /// How large a pixel of the picture is on the screen, in pixels of the screen.
    zoom: Cell<f64>,
    /// What is being drawn finely just now.
    fine: RefCell<Option<(Arc<Figure>, Arc<Stop>)>>,
    broken: RefCell<Weak<Solid>>,
    /// Says that what was a model is a picture now.
    over: glib::WeakRef<gtk::Box>,
}

// ---- the options row ----

/// Names that can be as long as they like.
fn short_names(d: &gtk::DropDown) {
    for (wide, list) in [(16, false), (44, true)] {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(move |_, item| {
            let l = gtk::Label::builder().ellipsize(pango::EllipsizeMode::End).max_width_chars(wide).xalign(0.0).build();
            item.downcast_ref::<gtk::ListItem>().expect("a list item").set_child(Some(&l));
        });
        f.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            if let (Some(l), Some(s)) = (item.child().and_downcast::<gtk::Label>(), item.item().and_downcast::<gtk::StringObject>()) {
                let s = s.string();
                l.set_text(&s);
                // The list is no wider than it must be, and that counts a shortened name as short.
                l.set_width_chars(if list { s.chars().count().min(wide as usize) as i32 } else { -1 });
            }
        });
        if list { d.set_list_factory(Some(&f)) } else { d.set_factory(Some(&f)) }
    }
}

pub fn wire(app: &Rc<App>) {
    let tb = options::toolbar(app);
    let open = gtk::Button::builder().label("Open Model…").css_classes(["choice"]).tooltip_text("Puts a 3D model on a layer of its own: .stl, .obj, .3mf, .step and more").focus_on_click(false).valign(gtk::Align::Center).build();
    let a = app.clone();
    open.connect_clicked(move |_| choose(&a));
    app.bars.add(&open, |t, _| t == Tool::Model);

    let held = gtk::Box::builder().spacing(6).build();
    let grid = gtk::Grid::builder().column_homogeneous(true).row_spacing(2).column_spacing(2).build();
    let views: Vec<gtk::Button> = VIEWS.iter().enumerate().map(|(i, v)| {
        let b = gtk::Button::builder().label(v.0).css_classes(["flat", "tool", "words"]).focus_on_click(false).build();
        // The corner above, the sides by twos below it.
        let (x, y, w) = if i == 0 { (0, 0, 2) } else { ((i as i32 - 1) % 2, (i as i32 + 1) / 2, 1) };
        grid.attach(&b, x, y, w, 1);
        let a = app.clone();
        b.connect_clicked(move |_| {
            let size = size(&a);
            pose(&a, "Turn 3D Model", false, |f| f.show_so(size, |f| f.look_from(VIEWS[i].1, VIEWS[i].2, 0.0)));
        });
        b
    }).collect();
    let board = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["board"]).build();
    board.append(&grid);
    let line_of = |name: &str, w: &gtk::Widget| {
        let l = line(&[gtk::Label::builder().label(name).xalign(0.0).hexpand(true).css_classes(["dim"]).build().upcast_ref(), w]);
        board.append(&l);
    };
    let turns: Vec<gtk::SpinButton> = TURNS.iter().enumerate().map(|(i, (name, far, tip))| {
        let s = fine(-far, *far, 0.0, tip);
        s.set_width_chars(7);
        s.set_wrap(*far == 180.0);
        line_of(name, s.upcast_ref());
        let a = app.clone();
        s.connect_value_changed(move |s| {
            let v = s.value() as f32;
            pose(&a, "Turn 3D Model", true, |f| {
                let mut to = [f.pose.turn, f.pose.tilt, f.pose.roll];
                to[i] = v;
                f.look_from(to[0], to[1], to[2]);
            });
        });
        s
    }).collect();
    let up = drop_down(&UPS.map(|u| u.0), "Which way is up in the file. Not every kind of file says so.");
    line_of("Up", up.upcast_ref());
    let a = app.clone();
    on_list(&up, move |i| {
        let size = size(&a);
        pose(&a, "Change 3D Model", false, |f| f.show_so(size, |f| f.pose.up = UPS[i].1));
    });
    let over = gtk::Popover::builder().child(&board).build();
    // As wide for every name: the rest of the row stays where it is while the model turns.
    let view = gtk::Label::builder().label("View").width_chars(13).xalign(0.0).build();
    let views_of = gtk::MenuButton::builder().child(&view).always_show_arrow(true).focus_on_click(false).valign(gtk::Align::Center).css_classes(["choice"]).tooltip_text("From where it is seen").popover(&over).build();
    let a = app.clone();
    over.connect_closed(move |_| a.keys_to_canvas());
    held.append(&views_of);

    let part = drop_down(&["All of it"], "Which part of the file shows");
    short_names(&part);
    let a = app.clone();
    on_list(&part, move |i| {
        let size = size(&a);
        pose(&a, "Change 3D Model", false, |f| f.show_so(size, |f| f.choose(i.checked_sub(1))));
    });
    if let Some(p) = part_of::<gtk::Popover>(part.upcast_ref()) {
        let a = app.clone();
        p.connect_closed(move |_| a.keys_to_canvas());
    }
    held.append(&part);
    let a = app.clone();
    held.append(&icons::button("fit", "As large as fits the picture, in the middle", move || {
        let size = size(&a);
        // A picture that only holds models: as large as fits however it is turned.
        let only = a.pic().is_some_and(|p| p.ed.borrow().doc.only_models());
        pose(&a, "Resize 3D Model", false, |f| if only { f.fit_room(size) } else { f.fit(size) });
    }));
    held.append(&carving::lay(app));
    held.append(&switch(&tb, "perspective", "perspective", "Perspective: what is near is larger", |o| o.model.perspective, |o, v| o.model.perspective = v));
    held.append(&switch(&tb, "round", "facets", "Smooth: round where it was meant to be round (off: every flat face shows)", |o| o.model.style.smooth, |o, v| o.model.style.smooth = v));
    let own = pick(&tb, "Its colors: the file's own, or the one last picked in the Colors window", &[("File's Colors", true), ("One Color", false)], |o| o.model.style.own_colors, |o, v| o.model.style.own_colors = v);
    held.append(&own);
    let outline = fine(0.0, 100.0, 0.0, "How wide the dark lines round it and along its edges are, in pixels");
    number(&tb, &outline, |o| o.model.style.outline as f64, |o, v| o.model.style.outline = v as f32);
    held.append(&line(&[label("Outline").upcast_ref(), outline.upcast_ref()]));
    let save = gtk::Button::builder().label("Save Model…").css_classes(["choice"]).tooltip_text("As 3MF, STL, OBJ, PLY or glTF, with what is painted on it").focus_on_click(false).valign(gtk::Align::Center).build();
    let a = app.clone();
    save.connect_clicked(move |_| a.run("save-model"));
    held.append(&save);
    let about = gtk::Label::new(None);
    let (size_of, spins, lock) = carving::sizes(&about);
    held.append(&size_of);
    carving::wire_sizes(app, spins, &lock);
    app.bars.add(&held, |t, _| t == Tool::Model);

    // Only there while it is a model that is filled.
    let edges = fine(0.0, 180.0, 30.0, "On a 3D model a fill stops where the surface turns by more than so many degrees. 180: nowhere");
    edges.set_width_chars(5);
    number(&tb, &edges, |o| o.edge, |o, v| o.edge = v);
    let edges = line(&[label("Edges").upcast_ref(), edges.upcast_ref()]);
    let of_fill = gtk::Box::builder().build();
    of_fill.append(&edges);
    app.bars.add(&of_fill, |t, _| t == Tool::PaintBucket);

    let notes = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(22).build();
    app.over.add_overlay(&notes);
    let bar = Bar {
        held, view, views, turns, up, part, own, about, edges, notes,
        of: RefCell::default(),
        setting: Cell::new(false),
        reading: RefCell::default(),
        drawing: Cell::new(false),
        zoom: Cell::new(1.0),
        fine: RefCell::default(),
        broken: RefCell::default(),
        over: glib::WeakRef::new(),
    };
    let _ = app.figure.set(bar);
    let a = app.clone();
    app.win.connect_destroy(move |_| {
        a.figure.get().iter().for_each(|b| b.reading.borrow().iter().for_each(|s| s.stop()));
    });
}

fn on_list(d: &gtk::DropDown, f: impl Fn(usize) + 'static) {
    d.connect_selected_notify(move |d| f(d.selected() as usize));
}

fn size(app: &App) -> (u32, u32) {
    app.pic().map_or(SIZE, |p| (p.size().0 as u32, p.size().1 as u32))
}

/// Changes the one in hand. `join`: as part of the last step, if that was the same.
fn pose(app: &Rc<App>, name: &'static str, join: bool, f: impl FnOnce(&mut Figure)) {
    if app.figure.get().is_none_or(|b| b.setting.get()) {
        return;
    }
    if app.pic().is_some_and(|p| p.ed.borrow_mut().pose(name, join, f)) {
        app.changed();
    }
}

/// Puts the row the way the model in hand is.
pub fn show(app: &Rc<App>) {
    let Some(b) = app.figure.get() else { return };
    b.edges.set_visible(on_model(app));
    if app.tool.get() != Tool::Model {
        return;
    }
    let now = app.pic().and_then(|p| p.ed.borrow().figure().map(|f| (f.pose, f.solid.clone(), f.shows())));
    b.held.set_visible(now.is_some());
    let Some((p, solid, (faces, size))) = now else { return };
    b.over.upgrade().iter().for_each(take_away);
    b.setting.set(true);
    if !Weak::ptr_eq(&b.of.borrow(), &Arc::downgrade(&solid)) {
        let names: Vec<&str> = ["All of it"].into_iter().chain(solid.groups.iter().map(|g| g.name.as_str())).collect();
        b.part.set_model(Some(&gtk::StringList::new(&names)));
        b.of.replace(Arc::downgrade(&solid));
    }
    let select = |d: &gtk::DropDown, i: usize| if d.selected() as usize != i { d.set_selected(i as u32) };
    select(&b.part, p.group.map_or(0, |g| g + 1));
    b.part.set_visible(solid.groups.len() > 1);
    select(&b.up, UPS.iter().position(|u| u.1 == p.up).unwrap_or(0));
    for (s, v) in b.turns.iter().zip([p.turn, p.tilt, p.roll]) {
        // Not while nothing changed: someone may be typing there.
        if (s.value() - v as f64).abs() > 0.005 {
            s.set_value(v as f64);
        }
    }
    let view = p.view();
    for (i, v) in b.views.iter().enumerate() {
        if view == Some(i) { v.add_css_class("on") } else { v.remove_css_class("on") }
    }
    b.view.set_text(&format!("View: {}", view.map_or("Turned", |i| VIEWS[i].0)));
    b.own.set_visible(solid.colored());
    b.about.set_text(&about(&solid, faces, size));
    b.setting.set(false);
}

/// 1234567 as 1,234,567.
fn count(n: usize) -> String {
    let s = n.to_string();
    let first = s.len() % 3;
    let mut out = s[..first].to_string();
    for (i, c) in s[first..].chars().enumerate() {
        if i % 3 == 0 && !out.is_empty() {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The layer being worked on is a model.
fn on_model(app: &App) -> bool {
    app.pic().is_some_and(|p| p.ed.borrow().doc.layer().figure().is_some())
}

/// How many triangles, and how large in what the file counts in.
pub fn about(s: &Solid, faces: usize, size: [f32; 3]) -> String {
    let one = |v: f32| if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}").trim_end_matches(".0").to_string() };
    let most = size.iter().copied().fold(0.0, f32::max);
    // glTF counts in meters, whatever it is.
    let small = s.unit == "m" && most < 1.0;
    let (unit, size, most) = if small { ("mm", size.map(|v| v * 1000.0), most * 1000.0) } else { (s.unit, size, most) };
    let unit = if unit.is_empty() { String::new() } else { format!(" {unit}") };
    // In what nobody knows, and then it can be anything: not a row of zeros.
    let size = if most >= 1.0 && most < 1e6 { format!(", {} × {} × {}{unit}", one(size[0]), one(size[1]), one(size[2])) } else { String::new() };
    format!("{} triangles{size}", count(faces))
}

// ---- files ----

/// A line at the bottom of the canvas with a button at its end.
pub fn note(app: &App, text: &str, button: &gtk::Button) -> Option<(gtk::Box, gtk::Label)> {
    let b = app.figure.get()?;
    let words = gtk::Label::builder().label(text).wrap(true).max_width_chars(70).xalign(0.0).build();
    let card = gtk::Box::builder().spacing(12).css_classes(["panel", "note"]).halign(gtk::Align::Center).build();
    card.append(&words);
    card.append(button);
    b.notes.append(&card);
    Some((card, words))
}

/// One that stays until it has been read.
pub fn tell(app: &App, text: &str) -> Option<gtk::Box> {
    let shut = gtk::Button::builder().child(&icons::icon("close", 12)).css_classes(["flat", "tool"]).focus_on_click(false).valign(gtk::Align::Center).tooltip_text("Close").build();
    let (card, _) = note(app, text, &shut)?;
    let c = card.downgrade();
    shut.connect_clicked(move |_| c.upgrade().iter().for_each(take_away));
    Some(card)
}

/// One that goes by itself after a while.
pub fn mention(app: &App, text: &str) -> Option<gtk::Box> {
    let card = tell(app, text)?;
    let c = card.downgrade();
    glib::timeout_add_local_once(Duration::from_secs(12), move || c.upgrade().iter().for_each(take_away));
    Some(card)
}

pub fn take_away(card: &gtk::Box) {
    if let Some(all) = card.parent().and_downcast::<gtk::Box>() {
        all.remove(card);
    }
}

/// Reads a file beside the window. `None`: called off.
pub async fn read(app: &Rc<App>, path: &Path) -> Option<Result<Arc<Solid>, String>> {
    let bar = app.figure.get()?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (stop, off) = (Arc::new(Stop::default()), Rc::new(Cell::new(false)));
    bar.reading.borrow_mut().push(stop.clone());
    let cancel = gtk::Button::builder().label("Cancel").css_classes(["small-text"]).focus_on_click(false).valign(gtk::Align::Center).build();
    let (card, words) = note(app, &format!("Reading {name}…"), &cancel)?;
    // Most are there before anyone could read that.
    card.set_visible(false);
    let (s, o, c) = (stop.clone(), off.clone(), card.downgrade());
    cancel.connect_clicked(move |_| {
        s.stop();
        o.set(true);
        c.upgrade().iter().for_each(|c| c.set_visible(false));
    });
    let begun = Instant::now();
    let (c, o) = (card.clone(), off.clone());
    let clock = glib::timeout_add_local(Duration::from_millis(400), move || {
        c.set_visible(!o.get());
        let s = begun.elapsed().as_secs();
        if s >= 3 {
            words.set_text(&format!("Reading {name}… {s} s"));
        }
        glib::ControlFlow::Continue
    });
    let (p, s) = (path.to_path_buf(), stop.clone());
    let read = later(move || model::open(&p, &s)).await;
    clock.remove();
    bar.notes.remove(&card);
    bar.reading.borrow_mut().retain(|s| !Arc::ptr_eq(s, &stop));
    if off.get() || app.win.application().is_none() {
        app.tidy();
        return None;
    }
    let solid = match read {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Some(Err(e)),
        Err(()) => return Some(Err("thrivePaint can't read this file".into())),
    };
    if !solid.missing.is_empty() {
        tell(app, &format!("{}: not there, so without it: {}", path.file_name().unwrap_or_default().to_string_lossy(), solid.missing.join(", ")));
    }
    Some(Ok(Arc::new(solid)))
}

/// A new one shows the file's colors and is gray where it has none; the rest is as it was last.
pub fn looks(app: &App) -> Looks {
    let mut looks: Looks = app.o.borrow().model;
    (looks.style.color, looks.style.own_colors) = (GRAY, true);
    looks
}

fn made(app: &App, solid: Arc<Solid>, size: (u32, u32)) -> Figure {
    Figure::new(solid, size, looks(app))
}

pub fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Opens one as a picture of its own.
pub async fn open(app: &Rc<App>, path: &Path) -> Result<(), String> {
    let Some(solid) = read(app, path).await else { return Ok(()) };
    let layer = Layer::of_model(stem(path), made(app, solid?, SIZE));
    app.folder.replace(path.parent().map(Path::to_path_buf));
    // Just large enough to hold the model however it is turned.
    let mut doc = Document::of(SIZE.0, SIZE.1, vec![layer]);
    ops::make_room(&mut doc, true);
    doc.at = (0, 0);
    let mut ed = Editor::new(doc, "Open");
    // Nothing is lost yet if it is closed again.
    ed.mark_saved();
    // Not the model's own file: saving must never go over that.
    let mut pic = Pic::new(ed, None, None);
    pic.title = Some(stem(path));
    app.leave_pic();
    app.set_tool(Tool::Model);
    app.add_pic(pic);
    Ok(())
}

/// Opens one as a layer of a picture that is open.
pub async fn add(app: &Rc<App>, pic: &Rc<Pic>, path: &Path) -> Result<(), String> {
    let Some(solid) = read(app, path).await else { return Ok(()) };
    let solid = solid?;
    // Closed meanwhile: then there is nothing to put it in.
    if !app.pics.borrow().iter().any(|p| Rc::ptr_eq(p, pic)) {
        return Ok(());
    }
    app.folder.replace(path.parent().map(Path::to_path_buf));
    app.go_to_pic(pic);
    app.leave_pic();
    app.canvas.let_go();
    app.set_tool(Tool::Model);
    let figure = made(app, solid, size(app));
    pic.ed.borrow_mut().add_model(stem(path), figure);
    app.show_settings();
    app.changed();
    Ok(())
}

/// Asks for one, for the picture that is open or as one of its own.
pub fn choose(app: &Rc<App>) {
    let a = app.clone();
    glib::spawn_future_local(async move {
        let paths: Vec<PathBuf> = io::choose(&a, "Open 3D Model", true).await;
        let (pic, mut wrong) = (a.pic(), vec![]);
        for path in paths {
            let done = match &pic {
                Some(p) => add(&a, p, &path).await,
                None => open(&a, &path).await,
            };
            if let Err(e) = done {
                wrong.push(format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
        if !wrong.is_empty() {
            dialogs::ask(&a, "Could not open", &wrong.join("\n"), &["OK"]).await;
        }
    });
}

// ---- drawing ----

/// A model is on the canvas that doesn't look yet as it should: that is seen to beside the window,
/// roughly while it moves and finely once it rests.
pub fn attend(app: &Rc<App>, zoom: f64) {
    let (Some(b), Some(pic)) = (app.figure.get(), app.pic()) else { return };
    b.zoom.set(zoom);
    let now = pic.ed.borrow().wanted().map(|(_, f)| f.clone()).filter(|f| !Weak::ptr_eq(&b.broken.borrow(), &Arc::downgrade(&f.solid)));
    // Something else is wanted before that one is done, or a hand is painting on it already.
    if let Some((_, stop)) = b.fine.borrow().as_ref().filter(|f| !now.as_ref().is_some_and(|n| n.same(&f.0))) {
        stop.stop();
    }
    if now.is_some() && !b.drawing.replace(true) {
        glib::spawn_future_local(work(app.clone()));
    }
}

async fn work(app: Rc<App>) {
    let Some(b) = app.figure.get() else { return };
    let mut rests: Option<(Arc<Figure>, Instant)> = None;
    loop {
        let next = app.pic().and_then(|p| {
            let (i, f) = p.ed.borrow().wanted().map(|(i, f)| (i, f.clone()))?;
            Some((p, i, f))
        });
        let Some((pic, i, f)) = next.filter(|n| !Weak::ptr_eq(&b.broken.borrow(), &Arc::downgrade(&n.2.solid))) else { break };
        let fine = f.up_to_date();
        if fine {
            let since = rests.filter(|r| r.0.same(&f)).map_or_else(Instant::now, |r| r.1);
            rests = Some((f.clone(), since));
            if since.elapsed() < REST {
                glib::timeout_future(Duration::from_millis(15)).await;
                continue;
            }
        }
        let stop = Arc::new(Stop::default());
        if fine {
            b.fine.replace(Some((f.clone(), stop.clone())));
        }
        let (g, size) = (f.clone(), (pic.size().0 as u32, pic.size().1 as u32));
        let how = if fine { Detail::Fine } else { Detail::Rough(b.zoom.get()) };
        let drawn = later(move || g.draw(size, how, &stop)).await;
        b.fine.replace(None);
        match drawn {
            Ok(Some(d)) => {
                let was = f.done();
                pic.ed.borrow_mut().show_drawn(i, d);
                // One that was only made ready to be painted on looks as before.
                if !was {
                    if fine && !pic.ed.borrow().busy() { app.changed() } else { app.canvas.redraw() }
                }
            }
            Ok(None) => {}
            Err(()) => {
                b.broken.replace(Arc::downgrade(&f.solid));
                tell(&app, "Something went wrong while drawing this 3D model.");
            }
        }
    }
    b.drawing.set(false);
}

/// A click where there is no model yet asks for one. Says whether it did.
pub fn asked(app: &Rc<App>, pic: &Pic) -> bool {
    if pic.ed.borrow().doc.layers.iter().any(|l| l.figure().is_some()) {
        return false;
    }
    let Some(b) = app.figure.get() else { return false };
    if pic.ed.borrow().drawn_over() && b.over.upgrade().is_none() {
        flat_now(app);
        return true;
    }
    choose(app);
    true
}

/// Says that what was a model a moment ago is none now.
pub fn flat_now(app: &App) {
    let Some(b) = app.figure.get() else { return };
    b.over.upgrade().iter().for_each(take_away);
    b.over.set(mention(app, "This layer is an ordinary picture now, not a 3D model any more. Undo brings the model back.").as_ref());
}

/// What to say at the bottom while there is none in hand, or while one is painted on.
pub fn hint(app: &App) -> Option<&'static str> {
    let held = app.pic().is_some_and(|p| p.ed.borrow().figure().is_some());
    if carving::laying(app) {
        return Some("Click on the face of the model it is to stand on.");
    }
    if matches!(app.tool.get(), Tool::Solid | Tool::Cut | Tool::Sculpt) && !app.pic().is_some_and(|p| p.ed.borrow().model().is_some()) {
        return Some("This is for 3D models. Click to open one, or make one of what you drew: 3D > 3D Model From Layer.");
    }
    if app.tool.get() == Tool::Sculpt {
        return sculpting::hint(app);
    }
    if app.tool.get() != Tool::Model && on_model(app) {
        return match app.tool.get() {
            Tool::Paintbrush | Tool::Pencil => Some("Paints on the surface of the 3D model; the right button uses the secondary color. The 3D Model tool (3) turns it."),
            Tool::Eraser => Some("Takes paint off the 3D model, down to the color it came with."),
            Tool::PaintBucket => Some("Click to fill the surface of the 3D model up to its edges; the right button uses the secondary color. Shift fills that color everywhere. Enter finishes."),
            Tool::CloneStamp => Some("Ctrl and click where to copy from, then paint it onto the surface of the 3D model."),
            Tool::Recolor => Some("Paints over one color of the 3D model with another."),
            _ => None,
        };
    }
    if app.tool.get() == Tool::Model && held && crate::sight::on(app) {
        return Some("Drag to turn the model (Shift: in steps). The right button moves the view, the wheel zooms. Ctrl and drag moves the model; a corner resizes it.");
    }
    (app.tool.get() == Tool::Model && !held).then_some("Click, or press Open Model…, to put a 3D model on a layer of its own. One that is there already is picked up by a click.")
}

/// Once for each picture: a file keeps what it looks like, not the model.
pub fn saved(app: &App, pic: &Pic) {
    if pic.ed.borrow().doc.layers.iter().any(|l| l.figure().is_some()) && !pic.told.replace(true) {
        mention(app, "Saved. This file has the 3D model as pixels. The model itself, with what is painted on it, is saved with File > Save 3D Model As…");
    }
}

/// After the model itself was saved: what isn't in the file, if there is anything.
pub fn model_saved(app: &App, file: &str, only: bool, bare: bool, part: bool) {
    let rest = match (bare, part) {
        (true, _) => "Its colors are not in it: to keep those, save it as 3MF, OBJ, PLY or glTF as well.",
        (_, true) => "Only the part that shows is in it.",
        _ if !only => "Only the 3D model is in it, not the rest of the picture.",
        _ => return app.bars.show_status(&format!("Saved {file}.")),
    };
    mention(app, &format!("Saved {file}. {rest}"));
}
