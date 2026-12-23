//! File > Acquire > From Scanner: a new picture from a scanner, through SANE's `scanimage`, as
//! Paint.NET gets one through Windows' scanning. Which scanner, where the paper is (the glass or
//! the feeder, if it has both), in colour or gray, and how many dots to an inch.

use crate::{app::{later, App}, bars, dialogs};
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, ffi::OsStr, path::PathBuf, rc::Rc};
use thrivepaint_core::files;

/// Something to scan with is installed.
pub fn can() -> bool {
    glib::find_program_in_path("scanimage").is_some()
}

/// What a scanner offers, as `scanimage -A` lists it, and what it starts with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offers {
    pub modes: Vec<String>,
    pub mode: usize,
    pub sources: Vec<String>,
    pub source: usize,
    pub dpis: Vec<u32>,
    pub dpi: usize,
}

/// Resolutions offered from a range.
const DPIS: [u32; 10] = [75, 100, 150, 200, 300, 400, 600, 1200, 2400, 4800];

/// From `--mode Gray|Color [Gray]` and its like; an option that is "inactive" isn't offered.
pub fn offers(text: &str) -> Offers {
    let mut o = Offers::default();
    for line in text.lines() {
        let line = line.trim_start();
        let Some((name, rest)) = line.strip_prefix("--").and_then(|l| l.split_once(' ')) else { continue };
        let Some((values, was)) = rest.rsplit_once(" [") else { continue };
        let was = was.trim_end_matches(']');
        if was == "inactive" {
            continue;
        }
        let values = values.split(" (").next().unwrap_or(values);
        match name {
            "mode" | "source" => {
                let list: Vec<String> = values.split('|').map(str::to_string).collect();
                let at = list.iter().position(|v| v == was).unwrap_or(0);
                if name == "mode" {
                    // In colour unless it can't, as a photo is.
                    o.mode = list.iter().position(|v| v.eq_ignore_ascii_case("color")).unwrap_or(at);
                    o.modes = list;
                } else {
                    (o.sources, o.source) = (list, at);
                }
            }
            "resolution" => {
                let values = values.trim_end_matches("dpi");
                let mut list: Vec<u32> = if let Some((lo, hi)) = values.split_once("..") {
                    let (lo, hi) = (lo.parse().unwrap_or(1), hi.parse().unwrap_or(9600));
                    DPIS.iter().copied().filter(|d| (lo..=hi).contains(d)).collect()
                } else {
                    values.split('|').filter_map(|v| v.parse().ok()).collect()
                };
                let was: Option<u32> = was.trim_end_matches("dpi").parse().ok();
                if let Some(w) = was.filter(|w| !list.contains(w)) {
                    list.push(w);
                    list.sort();
                }
                // 300 when it can, as a photo or a page wants.
                o.dpi = list.iter().position(|d| *d == 300).or_else(|| list.iter().position(|d| Some(*d) == was)).unwrap_or(0);
                o.dpis = list;
            }
            _ => {}
        }
    }
    o
}

/// The scanners `scanimage -f "%d|%v %m%n"` found: their names for scanimage, and to show.
pub fn scanners(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(|l| l.split_once('|')).map(|(id, name)| (id.to_string(), format!("{} ({id})", name.trim()))).collect()
}

/// Runs scanimage; what it wrote, or what went wrong in its own words.
async fn run(args: &[&str], running: &Rc<RefCell<Option<gio::Subprocess>>>) -> Result<String, String> {
    let mut argv: Vec<&OsStr> = vec![OsStr::new("scanimage")];
    argv.extend(args.iter().map(OsStr::new));
    let p = gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE).map_err(|e| e.to_string())?;
    running.replace(Some(p.clone()));
    let out = p.communicate_utf8_future(None).await;
    running.replace(None);
    let (out, err) = out.map_err(|e| e.to_string())?;
    if p.is_successful() {
        Ok(out.map(|s| s.to_string()).unwrap_or_default())
    } else {
        let err = err.map(|s| s.to_string()).unwrap_or_default();
        Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("The scanner stopped.").trim().trim_start_matches("scanimage: ").to_string())
    }
}

fn pick(d: &gtk::DropDown, items: &[String], at: usize) {
    let names: Vec<&str> = items.iter().map(String::as_str).collect();
    d.set_model(Some(&gtk::StringList::new(&names)));
    d.set_selected(at as u32);
}

pub fn open(app: &Rc<App>) {
    let g = gtk::Grid::builder().row_spacing(10).column_spacing(12).build();
    let scanner = bars::drop_down(&["Looking for scanners…"], "Which scanner");
    scanner.set_sensitive(false);
    let source = bars::drop_down(&[], "Where the paper is");
    let mode = bars::drop_down(&[], "Color, gray or black and white");
    let dpi = bars::drop_down(&[], "How many dots to an inch");
    let said = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(46).css_classes(["dim"]).build();
    // Only what the scanner has said it can do is shown.
    let mut names = vec![];
    for (y, (name, w)) in [("Scanner", &scanner), ("Paper", &source), ("Picture type", &mode), ("Resolution", &dpi)].into_iter().enumerate() {
        let l = gtk::Label::builder().label(name).xalign(0.0).build();
        g.attach(&l, 0, y as i32, 1, 1);
        g.attach(w, 1, y as i32, 1, 1);
        w.set_hexpand(true);
        if y > 0 {
            w.set_visible(false);
            l.set_visible(false);
        }
        names.push(l);
    }
    g.attach(&said, 0, 4, 2, 1);
    let (win, yes, no) = dialogs::dialog(app, "From Scanner", &g, "Scan");
    yes.set_sensitive(false);
    let running: Rc<RefCell<Option<gio::Subprocess>>> = Rc::default();
    let devices: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let offered: Rc<RefCell<Offers>> = Rc::default();
    // Closed while scanning: the scan stops.
    let r = running.clone();
    win.connect_close_request(move |_| {
        if let Some(p) = r.borrow().as_ref() {
            p.force_exit();
        }
        glib::Propagation::Proceed
    });
    let show_offers = {
        let (source, mode, dpi, offered) = (source.clone(), mode.clone(), dpi.clone(), offered.clone());
        move |o: Offers| {
            pick(&mode, &o.modes, o.mode);
            pick(&dpi, &o.dpis.iter().map(|d| format!("{d} dpi")).collect::<Vec<_>>(), o.dpi);
            pick(&source, &o.sources, o.source);
            for (w, l, any) in [(&source, &names[1], o.sources.len() > 1), (&mode, &names[2], !o.modes.is_empty()), (&dpi, &names[3], !o.dpis.is_empty())] {
                w.set_visible(any);
                l.set_visible(any);
            }
            offered.replace(o);
        }
    };
    let ask_offers = {
        let (running, devices, said, yes) = (running.clone(), devices.clone(), said.clone(), yes.clone());
        let show = show_offers.clone();
        move |i: usize| {
            let Some((id, _)) = devices.borrow().get(i).cloned() else { return };
            let (running, said, yes, show) = (running.clone(), said.clone(), yes.clone(), show.clone());
            yes.set_sensitive(false);
            said.set_text("Asking the scanner what it can do…");
            glib::spawn_future_local(async move {
                match run(&["-A", "-d", &id], &running).await {
                    Ok(text) => {
                        show(offers(&text));
                        said.set_text("");
                        yes.set_sensitive(true);
                    }
                    Err(e) => said.set_text(&e),
                }
            });
        }
    };
    let ask = ask_offers.clone();
    scanner.connect_selected_notify(move |d| ask(d.selected() as usize));
    {
        let (running, devices, said, scanner, win) = (running.clone(), devices.clone(), said.clone(), scanner.clone(), win.clone());
        glib::spawn_future_local(async move {
            match run(&["-f", "%d|%v %m%n"], &running).await {
                Ok(text) if !scanners(&text).is_empty() => {
                    let list = scanners(&text);
                    let names: Vec<String> = list.iter().map(|d| d.1.clone()).collect();
                    devices.replace(list);
                    pick(&scanner, &names, 0);
                    scanner.set_sensitive(true);
                    // Until now only Cancel could have the keys, and Enter would press it.
                    if gtk::prelude::GtkWindowExt::focus(&win).is_none_or(|f| f == no) {
                        scanner.grab_focus();
                    }
                    ask_offers(0);
                }
                Ok(_) => {
                    pick(&scanner, &["No scanner".to_string()], 0);
                    said.set_text("No scanner was found. It has to be on, and plugged in or on the same network.");
                }
                Err(e) => said.set_text(&e),
            }
        });
    }
    let (a, w) = (app.clone(), win.clone());
    yes.connect_clicked(move |yes| {
        let Some((id, _)) = devices.borrow().get(scanner.selected() as usize).cloned() else { return };
        let o = offered.borrow().clone();
        let chosen = |list: &[String], d: &gtk::DropDown| list.get(d.selected() as usize).cloned();
        let (m, s) = (chosen(&o.modes, &mode), chosen(&o.sources, &source));
        let r = o.dpis.get(dpi.selected() as usize).copied();
        let file: PathBuf = glib::user_runtime_dir().join(format!("thrivepaint-scan-{}.png", std::process::id()));
        let mut args: Vec<String> = vec!["-d".into(), id, "--format=png".into(), format!("--output-file={}", file.display())];
        if let Some(m) = m {
            args.extend(["--mode".into(), m]);
        }
        if let Some(s) = s.filter(|_| o.sources.len() > 1) {
            args.extend(["--source".into(), s]);
        }
        if let Some(r) = r {
            args.extend(["--resolution".into(), r.to_string()]);
        }
        for w in [&scanner, &source, &mode, &dpi] {
            w.set_sensitive(false);
        }
        yes.set_sensitive(false);
        said.set_text("Scanning…");
        let (a, win, said, running, yes) = (a.clone(), w.clone(), said.clone(), running.clone(), yes.clone());
        let undo = [scanner.clone(), source.clone(), mode.clone(), dpi.clone()];
        glib::spawn_future_local(async move {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let done = run(&args, &running).await;
            if !win.is_visible() {
                let _ = std::fs::remove_file(&file);
                return;
            }
            let opened = match done {
                Ok(_) => {
                    let f = file.clone();
                    later(move || files::open(&f)).await.unwrap_or_else(|_| Err("thrivePaint can't read what the scanner sent".into()))
                }
                Err(e) => Err(e),
            };
            let _ = std::fs::remove_file(&file);
            match opened {
                Ok(files::Opened { mut doc, .. }) => {
                    if let Some(r) = r {
                        doc.dpi = r as f64;
                    }
                    win.close();
                    a.add_new(doc, "From Scanner");
                }
                Err(e) => {
                    said.set_text(&e);
                    undo.iter().for_each(|w| w.set_sensitive(true));
                    yes.set_sensitive(true);
                }
            }
        });
    });
    win.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_scanimage_says() {
        let text = "All options specific to device `test:0':\n  Scan Mode:\n    --mode Gray|Color [Gray]\n        Selects the scan mode.\n    --three-pass-order RGB|RBG [inactive]\n    --resolution 1..1200dpi (in steps of 1) [50]\n        Sets the resolution.\n    --source Flatbed|Automatic Document Feeder [Flatbed]\n";
        let o = offers(text);
        assert_eq!(o.modes, ["Gray", "Color"]);
        assert_eq!(o.mode, 1);
        assert_eq!(o.sources, ["Flatbed", "Automatic Document Feeder"]);
        assert_eq!(o.dpis, [50, 75, 100, 150, 200, 300, 400, 600, 1200]);
        assert_eq!(o.dpis[o.dpi], 300);
        let o = offers("    --mode Lineart|Gray [Gray]\n    --resolution 100|200dpi [200]\n    --source Flatbed [inactive]\n");
        assert_eq!((o.modes[o.mode].as_str(), o.dpis[o.dpi], o.sources.len()), ("Gray", 200, 0));
        assert_eq!(scanners("test:0|Noname frontend-tester\nairscan:e0:EPSON ES-500WII|ESCL EPSON\n"), [
            ("test:0".to_string(), "Noname frontend-tester (test:0)".to_string()),
            ("airscan:e0:EPSON ES-500WII".to_string(), "ESCL EPSON (airscan:e0:EPSON ES-500WII)".to_string()),
        ]);
    }
}
