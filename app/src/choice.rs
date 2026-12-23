//! A button that shows what is chosen as a picture and opens a little board with the others:
//! shapes, fills, dashes, the ends of a line.

use crate::sheet::Sheet;
use gtk::{gsk, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc};
use thrivepaint_core::geom::Pt;

/// Draws the choice with that number.
pub type Face = Rc<dyn Fn(usize, &Sheet, &gtk::Snapshot, f32, f32)>;
type Changed = Rc<dyn Fn(usize)>;

pub struct Choice {
    pub button: gtk::MenuButton,
    face: Sheet,
    at: Rc<Cell<usize>>,
    names: Vec<&'static str>,
    tip: &'static str,
    tiles: Vec<gtk::Button>,
    changed: RefCell<Option<Changed>>,
}

impl Choice {
    /// `groups` are headings (or none) with how many choices come under each.
    pub fn new(tip: &'static str, names: Vec<&'static str>, groups: &[(&str, usize)], across: usize, size: (i32, i32), face: Face) -> Rc<Choice> {
        let at = Rc::new(Cell::new(0));
        let picture = |of: Rc<Cell<usize>>| {
            let s = Sheet::new(size.0, size.1);
            let face = face.clone();
            s.set_can_target(false);
            s.on_draw(move |me, s, w, h| face(of.get(), me, s, w, h));
            s
        };
        let board = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).css_classes(["board"]).build();
        let mut tiles = vec![];
        for (name, n) in groups {
            if !name.is_empty() {
                board.append(&gtk::Label::builder().label(*name).halign(gtk::Align::Start).css_classes(["dim", "small-text"]).build());
            }
            let grid = gtk::Grid::new();
            for k in 0..*n {
                let i = tiles.len();
                let b = gtk::Button::builder().child(&picture(Rc::new(Cell::new(i)))).tooltip_text(names[i]).css_classes(["flat", "tool"]).build();
                grid.attach(&b, (k % across) as i32, (k / across) as i32, 1, 1);
                tiles.push(b);
            }
            board.append(&grid);
        }
        let face = picture(at.clone());
        face.set_valign(gtk::Align::Center);
        let button = gtk::MenuButton::builder().child(&face).always_show_arrow(true).focus_on_click(false).valign(gtk::Align::Center).css_classes(["choice"]).popover(&gtk::Popover::builder().child(&board).build()).build();
        let me = Rc::new(Choice { button, face, at, names, tip, tiles, changed: RefCell::default() });
        for (i, b) in me.tiles.iter().enumerate() {
            let c = me.clone();
            b.connect_clicked(move |_| {
                c.button.popdown();
                c.pick(i);
            });
        }
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE);
        let c = me.clone();
        wheel.connect_scroll(move |_, _, dy| {
            c.step(dy.signum() as i32);
            gtk::glib::Propagation::Stop
        });
        me.button.add_controller(wheel);
        me.set(0);
        me
    }

    pub fn on_change(&self, f: impl Fn(usize) + 'static) {
        self.changed.replace(Some(Rc::new(f)));
    }

    /// Shows another choice as the one made, without telling anyone.
    pub fn set(&self, i: usize) {
        self.tiles[self.at.replace(i)].remove_css_class("on");
        self.tiles[i].add_css_class("on");
        self.button.set_tooltip_text(Some(&format!("{}: {}", self.tip, self.names[i])));
        self.face.queue_draw();
    }

    pub fn pick(&self, i: usize) {
        self.set(i);
        let f = self.changed.borrow().clone();
        if let Some(f) = f {
            f(i);
        }
    }

    /// The next one, or the one before.
    pub fn step(&self, by: i32) {
        self.pick((self.at.get() as i32 + by).rem_euclid(self.names.len() as i32) as usize);
    }
}

/// Outlines from the drawing side, for GTK to fill.
pub fn path_of(rings: &[Vec<Pt>]) -> gsk::Path {
    let b = gsk::PathBuilder::new();
    for ring in rings.iter().filter(|r| r.len() > 1) {
        b.move_to(ring[0].x as f32, ring[0].y as f32);
        ring[1..].iter().for_each(|p| b.line_to(p.x as f32, p.y as f32));
        b.close();
    }
    b.to_path()
}
