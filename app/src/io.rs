//! Files and the clipboard.

use crate::{app::{App, later}, canvas, dialogs, figure, icons, model_saving, saving, view::Pic};
use gtk::{gdk, gio, glib, prelude::*};
use std::{path::{Path, PathBuf}, rc::Rc, sync::Arc};
use thrivepaint_core::{document::Document, editor::{Editor, Tool}, effect::Stop, files::{self, Kind, Options}, model, raster::Raster, document::Layer, selection::{Combine, Selection}, Px};

// ---- opening ----

fn filter<'a>(name: &str, endings: impl IntoIterator<Item = &'a &'static str>) -> gtk::FileFilter {
    let f = gtk::FileFilter::new();
    f.set_name(Some(name));
    endings.into_iter().for_each(|e| f.add_suffix(e));
    f
}

/// As it stands in a list of kinds.
fn filter_of(k: Kind) -> gtk::FileFilter {
    filter(&format!("{} (*.{})", k.label(), k.endings()[0]), k.endings())
}

/// Asks for files: 3D models, and pictures unless only those are wanted.
pub async fn choose(app: &Rc<App>, title: &str, only_models: bool) -> Vec<PathBuf> {
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let pictures = || Kind::ALL.iter().flat_map(|k| k.endings());
    let models = || model::Kind::ALL.iter().flat_map(|k| k.endings());
    if !only_models {
        filters.append(&filter("Pictures and 3D models", pictures().chain(models())));
        filters.append(&filter("Pictures", pictures()));
    }
    filters.append(&filter("3D models", models()));
    if !only_models {
        Kind::ALL.iter().for_each(|k| filters.append(&filter_of(*k)));
    }
    model::Kind::ALL.iter().for_each(|k| filters.append(&filter(&format!("{} (*.{})", k.label(), k.endings()[0]), k.endings())));
    let all = gtk::FileFilter::new();
    all.set_name(Some("All files"));
    all.add_pattern("*");
    filters.append(&all);
    let d = gtk::FileDialog::builder().title(title).filters(&filters).modal(true).build();
    if let Some(dir) = &*app.folder.borrow() {
        d.set_initial_folder(Some(&gio::File::for_path(dir)));
    }
    let list = d.open_multiple_future(Some(&app.win)).await;
    list.map_or(vec![], |list| (0..list.n_items()).filter_map(|i| list.item(i)?.downcast::<gio::File>().ok()?.path()).collect())
}

pub fn open_dialog(app: &Rc<App>) {
    let a = app.clone();
    glib::spawn_future_local(async move {
        let paths = choose(&a, "Open", false).await;
        open(&a, paths).await;
    });
}

/// Files as new layers of the picture that is open.
pub fn import_dialog(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let a = app.clone();
    glib::spawn_future_local(async move {
        let (mut layers, mut wrong) = (vec![], vec![]);
        for path in choose(&a, "Import From File", false).await {
            let (name, stem) = names(&path);
            a.folder.replace(path.parent().map(Path::to_path_buf));
            if model::Kind::of_name(&path).is_some() {
                if let Err(e) = figure::add(&a, &pic, &path).await {
                    wrong.push(format!("{name}: {e}"));
                }
                continue;
            }
            a.bars.show_status(&format!("Opening {name}…"));
            match later(move || files::open(&path)).await {
                Ok(Ok(o)) => {
                    let one = o.doc.layers.len() == 1;
                    layers.extend(o.doc.layers.into_iter().map(|l| {
                        let mut l = std::sync::Arc::unwrap_or_clone(l);
                        if one {
                            l.name = stem.clone();
                        }
                        l
                    }));
                }
                Ok(Err(e)) => wrong.push(format!("{name}: {e}")),
                Err(_) => wrong.push(format!("{name}: thrivePaint can't read this file")),
            }
        }
        // Closed meanwhile: then there is nothing to put them in.
        let there = a.pics.borrow().iter().any(|p| Rc::ptr_eq(p, &pic));
        if there && !layers.is_empty() {
            pic.ed.borrow_mut().import(layers);
            a.resized();
        }
        a.show_status();
        if !wrong.is_empty() {
            dialogs::ask(&a, "Could not import", &wrong.join("\n"), &["OK"]).await;
        }
    });
}

/// A file's name, and the same without its ending.
fn names(path: &Path) -> (String, String) {
    let text = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
    (text(path.file_name()), text(path.file_stem()))
}

pub async fn open(app: &Rc<App>, paths: Vec<PathBuf>) {
    let (mut wrong, mut more) = (vec![], None);
    for path in paths {
        let name = names(&path).0;
        if model::Kind::of_name(&path).is_some() {
            match figure::open(app, &path).await {
                Err(e) => wrong.push(format!("{name}: {e}")),
                Ok(()) => app.note_path(&path),
            }
            continue;
        }
        // Open already: go there instead of having it twice.
        let there = app.pics.borrow().iter().find(|p| p.path.borrow().as_deref() == Some(path.as_path())).cloned();
        if let Some(p) = there {
            app.go_to_pic(&p);
            continue;
        }
        app.bars.show_status(&format!("Opening {name}…"));
        let p = path.clone();
        match later(move || files::open(&p)).await {
            Ok(Ok(files::Opened { doc, kind, pages })) => {
                app.folder.replace(path.parent().map(Path::to_path_buf));
                let mut ed = Editor::new(doc, "Open");
                ed.mark_saved();
                let pic = Pic::new(ed, Some(path), Some(kind));
                pic.pages.set(pages);
                app.add_pic(pic);
                if let Some(p) = app.pic() {
                    app.note_recent(&p);
                }
                if pages > 1 {
                    more = Some(format!("{name} has {} pictures in it. This is the first.", many(kind, pages)));
                }
            }
            Ok(Err(e)) => wrong.push(format!("{name}: {e}")),
            Err(_) => wrong.push(format!("{name}: thrivePaint can't read this file")),
        }
        app.show_status();
    }
    more.iter().for_each(|m| app.bars.show_status(m));
    if !wrong.is_empty() {
        dialogs::ask(app, "Could not open", &wrong.join("\n"), &["OK"]).await;
    }
}

// ---- saving ----

/// JPEG XL only says that there is more than one.
fn many(kind: Kind, pages: u32) -> String {
    if kind == Kind::JpegXl { "several".into() } else { pages.to_string() }
}

/// What a picture is saved as: what it looks like, or the 3D model that is in it.
#[derive(Clone, Copy, PartialEq)]
enum As {
    Picture(Kind),
    Model(model::Kind),
}

impl As {
    fn ending(self) -> &'static str {
        match self {
            As::Picture(k) => k.endings()[0],
            As::Model(k) => k.endings()[0],
        }
    }

    fn filter(self) -> gtk::FileFilter {
        match self {
            As::Picture(k) => filter_of(k),
            // What is written of glTF is all in one file.
            As::Model(k) => filter(&format!("3D model: {} (*.{})", k.label(), k.endings()[0]), &k.endings()[..1]),
        }
    }
}

/// Saves, asking only what has to be asked. Says whether it was saved.
pub async fn save(app: &Rc<App>, pic: &Rc<Pic>, ask_where: bool) -> bool {
    let of_model = pic.solid.get().filter(|_| pic.ed.borrow().only_model()).map(|s| As::Model(s.0));
    let known = pic.path.borrow().clone().zip(pic.kind.get().map(As::Picture).or(of_model)).filter(|_| !ask_where);
    let (path, kind) = match known {
        Some(x) => x,
        None => match where_to(app, pic, false).await {
            Some(x) => x,
            None => return false,
        },
    };
    let kind = match kind {
        As::Picture(k) => k,
        As::Model(k) => return save_model(app, pic, path, k, (ask_where || of_model.is_none(), true)).await,
    };
    let over = pic.path.borrow().as_ref() == Some(&path);
    if over && pic.pages.get() > 1 {
        let what = format!("{} has {} pictures in it, and only the first was opened. Saved over it, that one is all that is left.", pic.name(), many(kind, pic.pages.get()));
        match dialogs::ask(app, "Give up the other pictures?", &what, &["Save As…", "Save Only This One", "Cancel"]).await {
            0 => return Box::pin(save(app, pic, true)).await,
            1 => {}
            _ => return false,
        }
    }
    {
        let mut e = pic.ed.borrow_mut();
        e.put_down();
        e.sharpen();
    }
    let (w, h) = pic.size();
    if w.max(h) > kind.most() as f64 {
        let what = format!("{} files can be {} pixels wide and high at most, and this picture is {w} × {h}.", kind.label(), kind.most());
        dialogs::ask(app, "Too large for this kind of file", &what, &["OK"]).await;
        return false;
    }
    let layers = pic.ed.borrow().doc.layers.len();
    let flatten = layers > 1 && !kind.keeps_layers();
    if flatten {
        let what = format!("{} keeps no layers. Flattening makes one layer of the {layers}; Undo brings them back.", kind.label());
        if dialogs::ask(app, "Flatten the picture?", &what, &["Flatten and Save", "Cancel"]).await != 0 {
            return false;
        }
    }
    // Asked once, and again when it is to be saved some other way. It starts as the last one of its kind was saved.
    let known = pic.options.get().filter(|o| o.0 == kind).map(|o| o.1);
    let start = known.or_else(|| app.save_options.borrow().iter().find(|o| o.0 == kind).map(|o| o.1)).unwrap_or(Options::of(kind));
    let (options, file) = if Options::any(kind) && (ask_where || known.is_none()) {
        let doc = pic.ed.borrow().doc.clone();
        let Some((options, file)) = saving::options(app, doc, kind, start).await else { return false };
        (options, Some(file))
    } else {
        (start, None)
    };
    if Options::any(kind) {
        pic.options.set(Some((kind, options)));
        let mut all = app.save_options.borrow_mut();
        all.retain(|o| o.0 != kind);
        all.push((kind, options));
    }
    if flatten {
        pic.ed.borrow_mut().flatten();
        app.changed();
    }
    let (doc, id) = {
        let e = pic.ed.borrow();
        (e.doc.clone(), e.history.now().id)
    };
    app.bars.show_status(&format!("Saving {}…", path.file_name().unwrap_or_default().to_string_lossy()));
    let to = path.clone();
    let done = later(move || match file {
        Some(f) => files::put(&to, &f),
        None => files::save(&doc, &to, kind, &options),
    })
    .await;
    app.show_status();
    match done {
        Ok(Ok(())) => {
            app.folder.replace(path.parent().map(Path::to_path_buf));
            pic.path.replace(Some(path));
            pic.kind.set(Some(kind));
            app.note_recent(pic);
            pic.solid.set(None);
            pic.pages.set(1);
            let mut e = pic.ed.borrow_mut();
            // Drawn on while it was being written: then that part isn't saved.
            if e.history.now().id == id {
                e.mark_saved();
            }
            drop(e);
            app.changed();
            figure::saved(app, pic);
            true
        }
        Ok(Err(e)) => {
            dialogs::ask(app, "Could not save", &e, &["OK"]).await;
            false
        }
        Err(_) => {
            dialogs::ask(app, "Could not save", "Something went wrong while writing the file.", &["OK"]).await;
            false
        }
    }
}

/// Saves the 3D model by itself, whatever else is in the picture.
pub async fn save_model_as(app: &Rc<App>, pic: &Rc<Pic>) {
    if let Some((path, As::Model(kind))) = where_to(app, pic, true).await {
        // A picture that has a file of its own keeps that.
        save_model(app, pic, path, kind, (true, pic.kind.get().is_none())).await;
    }
}

/// Writes the 3D model, and what has to lie beside its file. `ask`: how it is to be saved. `own`: from then
/// on that is the picture's file, if there is nothing else in the picture.
async fn save_model(app: &Rc<App>, pic: &Rc<Pic>, path: PathBuf, kind: model::Kind, (ask, own): (bool, bool)) -> bool {
    let (figure, only, id) = {
        let mut e = pic.ed.borrow_mut();
        e.put_down();
        let Some(f) = e.model_to_save() else { return false };
        (f, own && e.only_model(), e.history.now().id)
    };
    let (file, stem) = names(&path);
    let known = pic.solid.get().filter(|s| s.0 == kind).map(|s| s.1);
    let start = known.or_else(|| app.model_options.borrow().iter().find(|o| o.0 == kind).map(|o| o.1)).unwrap_or_default();
    // Nothing turns by itself: the numbers in the file are those it was opened with.
    let start = known.unwrap_or(model::Keep { up: figure.pose.up, whole: false, ..start });
    let (keep, written) = if ask && model_saving::any(&figure, kind) {
        let Some(x) = model_saving::options(app, figure.clone(), kind, stem, start).await else { return false };
        x
    } else {
        app.bars.show_status(&format!("Saving {file}…"));
        let f = figure.clone();
        let made = later(move || f.write(kind, &stem, env!("CARGO_PKG_VERSION"), &start, &Stop::default())).await;
        app.show_status();
        let wrong = match made {
            Ok(Ok(w)) => Ok(w),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("Something went wrong while writing the file.".into()),
        };
        match wrong {
            Ok(w) => (start, Arc::new(w)),
            Err(e) => {
                dialogs::ask(app, "Could not save", &e, &["OK"]).await;
                return false;
            }
        }
    };
    // What lies beside it can be somebody else's. Beside its own file it is from the last time.
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let again = known.is_some() && pic.path.borrow().as_ref() == Some(&path);
    let there: Vec<&str> = written.files[1..].iter().map(|f| f.0.as_str()).filter(|n| !again && dir.join(n).exists()).collect();
    if !there.is_empty() {
        let what = format!("The model needs files beside it, and there are some with these names already: {}.", there.join(", "));
        if dialogs::ask(app, "Replace the files beside it?", &what, &["Replace", "Cancel"]).await != 0 {
            return false;
        }
    }
    let (to, w) = (path.clone(), written.clone());
    // The model comes last: until then there is nothing that names the others.
    let done = later(move || {
        w.files[1..].iter().try_for_each(|(name, data)| files::put(&dir.join(name), data).map_err(|e| format!("{name}: {e}")))?;
        files::put(&to, &w.files[0].1)
    })
    .await;
    if let Err(e) = done.unwrap_or_else(|_| Err("Something went wrong while writing the file.".into())) {
        dialogs::ask(app, "Could not save", &e, &["OK"]).await;
        return false;
    }
    app.folder.replace(path.parent().map(Path::to_path_buf));
    {
        let mut all = app.model_options.borrow_mut();
        all.retain(|o| o.0 != kind);
        all.push((kind, keep));
    }
    let bare = figure.has_colors() && !(keep.colors && kind.colors());
    let part = figure.pose.group.is_some() && !keep.whole;
    if only {
        pic.path.replace(Some(path));
        pic.kind.set(None);
        pic.solid.set(Some((kind, keep)));
        let mut e = pic.ed.borrow_mut();
        if !bare && !part && e.history.now().id == id {
            e.mark_saved();
        }
    }
    app.changed();
    figure::model_saved(app, &file, only, bare, part);
    true
}

/// Asks for a name. The kind is what the name ends with; choosing another one changes the ending.
#[allow(deprecated)]
async fn where_to(app: &Rc<App>, pic: &Rc<Pic>, only_models: bool) -> Option<(PathBuf, As)> {
    let (layers, model, only) = {
        let e = pic.ed.borrow();
        (e.doc.layers.len() > 1, e.model().is_some(), e.only_model())
    };
    let models = only || only_models;
    let was = pic.kind.get().filter(|_| !only_models).map(As::Picture).or(pic.solid.get().filter(|_| model).map(|s| As::Model(s.0)));
    let now = was.unwrap_or(if models { As::Model(model::Kind::ThreeMf) } else { As::Picture(if layers { Kind::Pdn } else { Kind::Png }) });
    let mut kinds: Vec<As> = if only_models { vec![] } else { Kind::ALL.map(As::Picture).to_vec() };
    if model {
        // What is most likely wanted comes first.
        let at = if models { 0 } else { kinds.len() };
        kinds.splice(at..at, model::Kind::SAVES.map(As::Model));
    }
    let of_name = {
        let kinds = kinds.clone();
        move |p: &Path| {
            let picture = Kind::of_name(p).map(As::Picture);
            let end = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
            let model = || model::Kind::SAVES.into_iter().map(As::Model).find(|k| end.as_deref() == Some(k.ending()));
            picture.or_else(model).filter(|k| kinds.contains(k))
        }
    };
    let stem = pic.path.borrow().as_ref().and_then(|p| p.file_stem()).map_or_else(|| pic.name(), |s| s.to_string_lossy().into_owned());
    // The newer one of GTK's windows for this doesn't tell when another kind is chosen.
    let title = if only_models { "Save 3D Model As" } else { "Save As" };
    let d = gtk::FileChooserDialog::builder().title(title).transient_for(&app.win).modal(true).action(gtk::FileChooserAction::Save).build();
    d.add_button("Cancel", gtk::ResponseType::Cancel);
    d.add_button("Save", gtk::ResponseType::Accept).add_css_class("suggested");
    d.set_default_response(gtk::ResponseType::Accept);
    let list: Vec<(As, gtk::FileFilter)> = kinds.iter().map(|k| (*k, k.filter())).collect();
    list.iter().for_each(|f| d.add_filter(&f.1));
    list.iter().filter(|f| f.0 == now).for_each(|f| d.set_filter(&f.1));
    d.set_current_name(&format!("{stem}.{}", now.ending()));
    let dir = pic.path.borrow().as_ref().and_then(|p| p.parent()).map(Path::to_path_buf).or(app.folder.borrow().clone());
    if let Some(dir) = dir {
        let _ = d.set_current_folder(Some(&gio::File::for_path(dir)));
    }
    let chosen = Rc::new(std::cell::Cell::new(now));
    let (c, of) = (chosen.clone(), of_name.clone());
    d.connect_filter_notify(move |d| {
        let Some(kind) = d.filter().and_then(|f| list.iter().find(|l| l.1 == f)).map(|l| l.0) else { return };
        c.set(kind);
        let Some(name) = d.current_name().filter(|n| !n.is_empty()) else { return };
        let of = of(Path::new(name.as_str()));
        if of != Some(kind) {
            let stem = if of.is_some() { name.rsplit_once('.').map_or(name.as_str(), |n| n.0) } else { name.as_str() };
            d.set_current_name(&format!("{stem}.{}", kind.ending()));
        }
    });
    let yes = d.run_future().await == gtk::ResponseType::Accept;
    let path = d.file().and_then(|f| f.path()).filter(|_| yes);
    d.destroy();
    let mut path = path?;
    let kind = match of_name(&path) {
        Some(k) => k,
        None => {
            // No ending, or none that is known: the one of the chosen kind is put behind it.
            let now = chosen.get();
            let name = format!("{}.{}", path.file_name()?.to_string_lossy(), now.ending());
            path.set_file_name(name);
            if path.exists() {
                let what = format!("{} is there already.", path.display());
                if dialogs::ask(app, "Replace the file?", &what, &["Replace", "Cancel"]).await != 0 {
                    return None;
                }
            }
            now
        }
    };
    Some((path, kind))
}

/// Asks about what isn't saved. `false`: leave everything open.
pub async fn may_close(app: &Rc<App>, pic: &Rc<Pic>) -> bool {
    if pic.is_saved() {
        return true;
    }
    app.go_to_pic(pic);
    let what = "What you did since it was last saved is lost otherwise.";
    match dialogs::ask(app, &format!("Save {}?", pic.name()), what, &["Save", "Don't Save", "Cancel"]).await {
        0 => save(app, pic, false).await,
        1 => true,
        _ => false,
    }
}

// ---- the clipboard ----

pub fn put(app: &Rc<App>, (w, h, px): (u32, u32, Vec<Px>)) {
    if w > 0 && h > 0 {
        app.win.clipboard().set_texture(&icons::texture(w, h, &px));
    }
}

/// The picture on the clipboard, or the one in a file copied in the file manager.
pub async fn get(app: &Rc<App>) -> Option<(u32, u32, Vec<Px>)> {
    let c = app.win.clipboard();
    let types = c.formats();
    if types.contains_type(gdk::FileList::static_type()) {
        let v = c.read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT).await.ok()?;
        let path = v.get::<gdk::FileList>().ok()?.files().first()?.path()?;
        let doc = later(move || files::open(&path)).await.ok()?.ok()?.doc;
        return Some((doc.w, doc.h, doc.flat().to_pixels()));
    }
    if !types.contains_type(gdk::Texture::static_type()) {
        return None;
    }
    let t = c.read_texture_future().await.ok()??;
    let mut d = gdk::TextureDownloader::new(&t);
    d.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = d.download_bytes();
    let (w, h) = (t.width() as usize, t.height() as usize);
    let px = (0..h).flat_map(|y| bytes[y * stride..][..w * 4].chunks_exact(4).map(|p| if p[3] == 0 { [0; 4] } else { [p[0], p[1], p[2], p[3]] })).collect();
    Some((w as u32, h as u32, px))
}

/// Notes whether the clipboard holds a selection, now and whenever it changes.
pub fn watch_clipboard(app: &Rc<App>) {
    let look = {
        let a = Rc::downgrade(app);
        move |c: &gdk::Clipboard| {
            let (a, c) = (a.clone(), c.clone());
            glib::spawn_future_local(async move {
                let there = selection_on(&c).await.is_some();
                if let Some(a) = a.upgrade() {
                    a.clip_selection(there);
                }
            });
        }
    };
    let c = app.win.clipboard();
    look(&c);
    c.connect_changed(look);
}

async fn selection_on(c: &gdk::Clipboard) -> Option<Vec<Vec<thrivepaint_core::geom::Pt>>> {
    if !c.formats().contains_type(glib::GString::static_type()) {
        return None;
    }
    let text = c.read_text_future().await.ok()??;
    Selection::outlines_of(&text)
}

/// Edit > Paste Selection.
pub fn paste_selection(app: &Rc<App>, how: Combine) {
    let a = app.clone();
    glib::spawn_future_local(async move {
        let Some(outlines) = selection_on(&a.win.clipboard()).await else {
            a.clip_selection(false);
            return a.bars.show_status("There is no selection on the clipboard.");
        };
        if let Some(pic) = a.pic() {
            pic.ed.borrow_mut().paste_selection(outlines, how);
            a.changed();
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
pub enum Into {
    Layer,
    NewLayer,
    NewImage,
}

pub fn paste(app: &Rc<App>, to: Into) {
    let a = app.clone();
    glib::spawn_future_local(async move {
        let Some((w, h, px)) = get(&a).await else {
            a.bars.show_status("There is no picture on the clipboard.");
            return;
        };
        let pic = a.pic().filter(|_| to != Into::NewImage);
        let Some(pic) = pic else {
            let doc = Document::of(w, h, vec![Layer::new("Background", Raster::from_pixels(w, h, &px))]);
            return a.add_new(doc, "Paste");
        };
        let (dw, dh) = pic.size();
        if w as f64 > dw || h as f64 > dh {
            let what = format!("It is {w} × {h}, the canvas {dw} × {dh}.");
            match dialogs::ask(&a, "The picture is larger than the canvas", &what, &["Enlarge the Canvas", "Keep the Canvas", "Cancel"]).await {
                0 => {
                    let dpi = pic.ed.borrow().doc.dpi;
                    pic.ed.borrow_mut().canvas_size((dw as u32).max(w), (dh as u32).max(h), dpi, (0, 0), [0; 4]);
                    a.resized();
                }
                1 => {}
                _ => return,
            }
        }
        a.set_tool(Tool::MovePixels);
        let view = canvas::on_screen(&a);
        let mut e = pic.ed.borrow_mut();
        if to == Into::Layer { e.paste(w, h, px, view) } else { e.paste_layer(w, h, px, view) }
        drop(e);
        a.changed();
    });
}
