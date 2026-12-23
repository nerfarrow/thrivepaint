//! thrivePaint: a paint program for thriveOS.

mod about;
mod adjust;
mod app;
mod bars;
mod canvas;
mod carving;
mod choice;
mod colors;
mod controls;
mod dialogs;
mod effects;
mod figure;
mod icons;
mod io;
mod lists;
mod model_saving;
mod options;
mod palettes;
mod panels;
mod printing;
mod profiles;
mod recent;
mod rulers;
mod saving;
mod scan;
mod sculpting;
mod settings;
mod sheet;
mod sight;
mod text;
mod trial;
mod view;
mod wrap;

use app::App;
use gtk::{gdk, gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use thrivepaint_core::document::Document;

pub const ID: &str = "com.nerfarrow.thrivePaint";

fn main() -> glib::ExitCode {
    settings::start();
    glib::set_application_name("thrivePaint");
    let gapp = gtk::Application::builder().application_id(ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    let app: Rc<RefCell<Option<Rc<App>>>> = Rc::default();
    gapp.connect_startup(|_| {
        dialogs::let_go_before_closing();
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        let display = gdk::Display::default().expect("a screen");
        gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        if let Some(s) = gtk::Settings::default() {
            s.set_gtk_application_prefer_dark_theme(true);
        }
        gtk::Window::set_default_icon_name(ID);
    });
    let window = {
        let app = app.clone();
        move |g: &gtk::Application| {
            // Closed windows leave nothing behind: the next one starts afresh.
            let there = app.borrow().clone().filter(|a| a.win.application().is_some());
            let a = there.unwrap_or_else(|| App::new(g));
            app.replace(Some(a.clone()));
            a.win.present();
            a
        }
    };
    let w = window.clone();
    gapp.connect_activate(move |g| {
        let a = w(g);
        if a.pic().is_none() {
            a.add_new(Document::new(800, 600, [255; 4]), "New Image");
        }
    });
    gapp.connect_open(move |g, files, _| {
        let a = window(g);
        let paths = files.iter().filter_map(|f| f.path()).collect();
        glib::spawn_future_local(async move { io::open(&a, paths).await });
    });
    gapp.run()
}
