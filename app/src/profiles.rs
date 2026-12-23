//! Image > Color Profile: which colors the picture's numbers stand for. "Convert" keeps the colors and
//! changes the numbers, "Assign" keeps the numbers. As in Paint.NET: the picture's own profile, the five
//! that are always there, and any taken from a file.

use crate::{app::App, dialogs::dialog, icons};
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use thrivepaint_core::color::{self, Known};

thread_local! {
    /// Profiles taken from files, for as long as the program runs.
    static FROM_FILES: RefCell<Vec<(String, Vec<u8>)>> = const { RefCell::new(vec![]) };
}

/// One in the list. No bytes: sRGB.
#[derive(Clone)]
struct Entry {
    name: String,
    icc: Option<Vec<u8>>,
}

impl Entry {
    fn bytes(&self) -> &[u8] {
        self.icc.as_deref().unwrap_or(Known::Srgb.icc())
    }
}

fn same(a: &Option<Vec<u8>>, b: &Option<Vec<u8>>) -> bool {
    let srgb = |x: &Option<Vec<u8>>| x.as_deref().is_none_or(|i| Known::of(i) == Some(Known::Srgb));
    a == b || srgb(a) && srgb(b)
}

pub fn color_profile(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let now = pic.ed.borrow().doc.profile();
    let now_name = now.as_deref().and_then(color::name).unwrap_or_else(|| color::SRGB.into());
    let mut list = vec![];
    if let Some(icc) = now.as_ref().filter(|i| Known::of(i).is_none()) {
        list.push(Entry { name: now_name.clone(), icc: Some(icc.clone()) });
    }
    list.extend(Known::ALL.map(|k| Entry { name: k.label().into(), icc: (k != Known::Srgb).then(|| k.icc().to_vec()) }));
    FROM_FILES.with_borrow(|f| {
        for (n, i) in f {
            if list.iter().all(|e| e.icc.as_ref() != Some(i)) {
                list.push(Entry { name: n.clone(), icc: Some(i.clone()) });
            }
        }
    });
    let names = gtk::StringList::new(&list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>());
    let pick = gtk::DropDown::builder().model(&names).width_request(240).build();
    pick.set_selected(list.iter().position(|e| same(&e.icc, &now)).unwrap_or(0) as u32);
    let list = Rc::new(RefCell::new(list));

    let g = gtk::Grid::builder().row_spacing(10).column_spacing(10).build();
    g.attach(&gtk::Label::builder().label("Current:").halign(gtk::Align::Start).build(), 0, 0, 1, 1);
    g.attach(&gtk::Label::builder().label(&now_name).halign(gtk::Align::Start).build(), 1, 0, 3, 1);
    g.attach(&gtk::Label::builder().label("New:").halign(gtk::Align::Start).build(), 0, 1, 1, 1);
    g.attach(&pick, 1, 1, 1, 1);
    let button = |icon: &str, tip: &str| gtk::Button::builder().child(&icons::icon(icon, 20)).tooltip_text(tip).css_classes(["flat", "tool"]).build();
    let (load, keep) = (button("open", "Use a color profile from a file (.icc, .icm)"), button("save", "Save this color profile as a file"));
    g.attach(&load, 2, 1, 1, 1);
    g.attach(&keep, 3, 1, 1, 1);

    let (win, convert, _) = dialog(app, "Color Profile", &g, "Convert");
    let assign = gtk::Button::with_label("Assign");
    convert.set_tooltip_text(Some("The colors stay as they look; their numbers change to say them in the new profile"));
    assign.set_tooltip_text(Some("The numbers stay as they are and are taken to be in the new profile: the colors look different"));
    if let Some(line) = convert.parent().and_downcast::<gtk::Box>() {
        line.insert_child_after(&assign, Some(&convert));
    }
    let chosen = {
        let (list, pick) = (list.clone(), pick.clone());
        move || list.borrow().get(pick.selected() as usize).cloned()
    };
    let refresh = {
        let (convert, assign, chosen, now) = (convert.clone(), assign.clone(), chosen.clone(), now.clone());
        move || {
            let differs = chosen().is_some_and(|e| !same(&e.icc, &now));
            convert.set_sensitive(differs);
            assign.set_sensitive(differs);
        }
    };
    refresh();
    pick.connect_selected_notify(glib::clone!(#[strong] refresh, move |_| refresh()));

    let w = win.downgrade();
    load.connect_clicked(glib::clone!(#[strong] list, #[weak] names, #[weak] pick, move |_| {
        let Some(win) = w.upgrade() else { return };
        glib::spawn_future_local(glib::clone!(#[strong] list, async move {
            let Some(path) = ask_file(&win, false, "").await else { return };
            let bytes = std::fs::read(&path).ok();
            let Some((bytes, name)) = bytes.and_then(|b| color::name(&b).map(|n| (b, n))) else {
                let more = format!("{} is no color profile for red, green and blue that thrivePaint can use.", path.display());
                tell(&win, "That file can't be used", &more).await;
                return;
            };
            let at = list.borrow().iter().position(|e| e.icc.as_deref() == Some(&bytes));
            let at = at.unwrap_or_else(|| {
                FROM_FILES.with_borrow_mut(|f| f.push((name.clone(), bytes.clone())));
                list.borrow_mut().push(Entry { name: name.clone(), icc: Some(bytes) });
                names.append(&name);
                list.borrow().len() - 1
            });
            pick.set_selected(at as u32);
        }));
    }));
    let w = win.downgrade();
    keep.connect_clicked(glib::clone!(#[strong] chosen, move |_| {
        let (Some(win), Some(e)) = (w.upgrade(), chosen()) else { return };
        glib::spawn_future_local(async move {
            let Some(path) = ask_file(&win, true, &format!("{}.icc", e.name.replace(['/', '\\'], "-"))).await else { return };
            if let Err(err) = std::fs::write(&path, e.bytes()) {
                tell(&win, "The profile wasn't saved", &format!("{}: {err}", path.display())).await;
            }
        });
    }));
    for (b, conv) in [(&convert, true), (&assign, false)] {
        let (a, w, chosen) = (app.clone(), win.clone(), chosen.clone());
        b.connect_clicked(move |_| {
            let Some(e) = chosen() else { return };
            let Some(pic) = a.pic() else { return };
            pic.ed.borrow_mut().set_profile(e.icc.as_deref(), conv);
            w.close();
            a.changed();
        });
    }
    win.present();
}

async fn ask_file(parent: &gtk::Window, save: bool, name: &str) -> Option<std::path::PathBuf> {
    let f = gtk::FileFilter::new();
    f.set_name(Some("Color profiles (*.icc, *.icm)"));
    ["icc", "icm", "ICC", "ICM"].iter().for_each(|e| f.add_suffix(e));
    let all = gtk::FileFilter::new();
    all.set_name(Some("All files"));
    all.add_pattern("*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&f);
    filters.append(&all);
    let d = gtk::FileDialog::builder().title(if save { "Save Color Profile" } else { "Open Color Profile" }).filters(&filters).modal(true).build();
    if save {
        d.set_initial_name(Some(name));
        d.save_future(Some(parent)).await.ok()?.path()
    } else {
        d.open_future(Some(parent)).await.ok()?.path()
    }
}

async fn tell(parent: &gtk::Window, text: &str, more: &str) {
    let d = gtk::AlertDialog::builder().modal(true).message(text).detail(more).buttons(["OK"]).build();
    let _ = d.choose_future(Some(parent)).await;
}
