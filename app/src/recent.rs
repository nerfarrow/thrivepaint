//! File > Open Recent: the last ten pictures opened or saved, each with a small picture of it, as
//! in Paint.NET. The list is kept in recent.ini beside window.ini, the small pictures in the cache.

use crate::{app::App, io, lists, sheet::Sheet};
use gtk::{gdk, glib, prelude::*};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

pub const MANY: usize = 10;

struct Slot {
    button: gtk::Button,
    thumb: Sheet,
    name: gtk::Label,
    folder: gtk::Label,
}

pub struct Recent {
    list: RefCell<Vec<(PathBuf, Option<gdk::Texture>)>>,
    slots: Vec<Slot>,
}

fn file() -> PathBuf {
    glib::user_config_dir().join("thrivepaint").join("recent.ini")
}

fn thumbs() -> PathBuf {
    glib::user_cache_dir().join("thrivepaint").join("recent")
}

/// Where a file's small picture is kept.
fn thumb_file(path: &Path) -> PathBuf {
    let key = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, &*path.to_string_lossy()).unwrap_or_default();
    thumbs().join(format!("{key}.png"))
}

impl Recent {
    pub fn new() -> Recent {
        let slots = (0..MANY)
            .map(|_| {
                let thumb = Sheet::new(64, 48);
                thumb.add_css_class("thumb");
                let name = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).max_width_chars(40).build();
                let folder = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).max_width_chars(40).css_classes(["dim", "small"]).build();
                let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).spacing(1).build();
                words.append(&name);
                words.append(&folder);
                let line = gtk::Box::builder().spacing(10).build();
                line.append(&thumb);
                line.append(&words);
                let button = gtk::Button::builder().child(&line).css_classes(["flat", "recent"]).visible(false).build();
                Slot { button, thumb, name, folder }
            })
            .collect();
        let me = Recent { list: RefCell::default(), slots };
        me.load();
        me
    }

    fn load(&self) {
        let f = glib::KeyFile::new();
        if f.load_from_file(file(), glib::KeyFileFlags::NONE).is_err() {
            return;
        }
        let list = (1..=MANY)
            .filter_map(|i| f.string("recent", &format!("file{i}")).ok())
            .map(|p| {
                let path = PathBuf::from(p.as_str());
                let t = gdk::Texture::from_filename(thumb_file(&path)).ok();
                (path, t)
            })
            .collect();
        self.list.replace(list);
        self.show();
    }

    fn save(&self) {
        let f = glib::KeyFile::new();
        let list = self.list.borrow();
        for (i, p) in list.iter().filter_map(|(p, _)| p.to_str()).enumerate() {
            f.set_string("recent", &format!("file{}", i + 1), p);
        }
        let to = file();
        if let Some(dir) = to.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = f.save_to_file(&to) {
            eprintln!("thrivepaint: {}: {e}", to.display());
        }
    }

    pub fn any(&self) -> bool {
        !self.list.borrow().is_empty()
    }

    /// Opened or saved: to the top of the list.
    pub fn note(&self, path: &Path, thumb: Option<gdk::Texture>) {
        if path.to_str().is_none() {
            return;
        }
        {
            let mut list = self.list.borrow_mut();
            let at = list.iter().position(|(p, _)| p == path);
            let had = at.and_then(|i| list.remove(i).1);
            list.insert(0, (path.to_path_buf(), thumb.clone().or(had)));
            let keep = MANY.min(list.len());
            for (gone, _) in list.drain(keep..) {
                let _ = std::fs::remove_file(thumb_file(&gone));
            }
        }
        if let Some(t) = thumb {
            keep_thumb(path, &t);
        }
        self.save();
        self.show();
    }

    /// The small picture of a file on the list, as it is on disk now.
    pub fn thumb(&self, path: &Path, t: &gdk::Texture) {
        let mut list = self.list.borrow_mut();
        let Some(entry) = list.iter_mut().find(|(p, _)| p == path) else { return };
        if entry.1.as_ref().is_some_and(|had| had == t) {
            return;
        }
        entry.1 = Some(t.clone());
        drop(list);
        keep_thumb(path, t);
        self.show();
    }

    pub fn clear(&self) {
        for (p, _) in self.list.take() {
            let _ = std::fs::remove_file(thumb_file(&p));
        }
        self.save();
        self.show();
    }

    fn show(&self) {
        let list = self.list.borrow();
        for (i, slot) in self.slots.iter().enumerate() {
            let Some((path, t)) = list.get(i) else {
                slot.button.set_visible(false);
                continue;
            };
            let name = path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
            slot.name.set_text(&format!("{} {name}", i + 1));
            slot.folder.set_text(&path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default());
            slot.button.set_tooltip_text(Some(&path.to_string_lossy()));
            lists::draw_thumb(&slot.thumb, t.clone());
            slot.button.set_visible(true);
        }
    }

    /// Into the File menu's Open Recent, where it has a place for each.
    pub fn wire(app: &Rc<App>, bar: &gtk::PopoverMenuBar) {
        // A menu in a menu is a popover of its own, which the menu bar doesn't look in.
        let mut menus = vec![];
        all_menus(bar.upcast_ref(), &mut menus);
        for (i, slot) in app.recent.slots.iter().enumerate() {
            let id = format!("recent-{i}");
            if !menus.iter().any(|m| m.add_child(&slot.button, &id)) {
                eprintln!("thrivepaint: no place in the menu for {id}");
            }
            let a = app.clone();
            slot.button.connect_clicked(move |b| {
                if let Some(menu) = b.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
                    menu.popdown();
                }
                let Some(path) = a.recent.list.borrow().get(i).map(|(p, _)| p.clone()) else { return };
                let a = a.clone();
                glib::spawn_future_local(async move { io::open(&a, vec![path]).await });
            });
        }
    }
}

fn keep_thumb(path: &Path, t: &gdk::Texture) {
    let to = thumb_file(path);
    if let Some(dir) = to.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = t.save_to_png(&to) {
        eprintln!("thrivepaint: {}: {e}", to.display());
    }
}

fn all_menus(w: &gtk::Widget, out: &mut Vec<gtk::PopoverMenu>) {
    let mut c = w.first_child();
    while let Some(w) = c {
        if let Some(m) = w.downcast_ref::<gtk::PopoverMenu>() {
            out.push(m.clone());
        }
        all_menus(&w, out);
        c = w.next_sibling();
    }
}
