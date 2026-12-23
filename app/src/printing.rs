//! File > Print: the picture as it shows, flattened, on paper, through the printing dialog. A tab of
//! its own, "Picture", picks how big, as Windows' photo printing offers: the whole page, a photo
//! size, or as big as the picture's resolution says, the whole picture or filling the size.

use crate::{app::App, bars};
use gtk::{cairo, glib, prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc};

/// Inches, the long side first; none for the whole page or the picture's own size.
const SIZES: [(&str, Option<(f64, f64)>); 6] = [
    ("Full page", None),
    ("8 × 10 in", Some((10.0, 8.0))),
    ("5 × 7 in", Some((7.0, 5.0))),
    ("4 × 6 in", Some((6.0, 4.0))),
    ("3.5 × 5 in", Some((5.0, 3.5))),
    ("Its own size, by its resolution", None),
];
const OWN: usize = SIZES.len() - 1;

thread_local! {
    /// The printer and its settings, and the size, as last printed with.
    static LAST: RefCell<Option<(gtk::PrintSettings, gtk::PageSetup)>> = const { RefCell::new(None) };
    static CHOICE: Cell<(usize, bool)> = const { Cell::new((0, false)) };
}

/// Where on a printable area of `page` points the picture goes, and how big: the frame it is
/// cut to, then its own place and size.
pub fn place(page: (f64, f64), picture: (f64, f64), dpi: f64, size: usize, fill: bool) -> ((f64, f64, f64, f64), (f64, f64, f64, f64)) {
    let (pw, ph) = picture;
    let landscape = pw > ph;
    let dpi = if dpi.is_finite() && dpi > 0.0 { dpi } else { 96.0 };
    let (mut fw, mut fh) = match SIZES.get(size).and_then(|s| s.1) {
        Some((long, short)) if landscape => (long * 72.0, short * 72.0),
        Some((long, short)) => (short * 72.0, long * 72.0),
        None if size == OWN => (pw / dpi * 72.0, ph / dpi * 72.0),
        None => page,
    };
    // Never bigger than the paper.
    let k = (page.0 / fw).min(page.1 / fh).min(1.0);
    fw *= k;
    fh *= k;
    let fill = fill && size != OWN;
    let s = if fill { (fw / pw).max(fh / ph) } else { (fw / pw).min(fh / ph) };
    let (iw, ih) = (pw * s, ph * s);
    let frame = ((page.0 - fw) / 2.0, (page.1 - fh) / 2.0, fw, fh);
    let at = (frame.0 + (fw - iw) / 2.0, frame.1 + (fh - ih) / 2.0, iw, ih);
    let frame = if fill { frame } else { at };
    (frame, at)
}

pub fn print(app: &Rc<App>) {
    let Some(pic) = app.pic() else { return };
    let (doc, name) = (pic.ed.borrow().doc.clone(), pic.name());
    let (w, h) = (doc.w as i32, doc.h as i32);
    let dpi = doc.dpi;
    let op = gtk::PrintOperation::new();
    op.set_n_pages(1);
    op.set_job_name(&name);
    op.set_unit(gtk::Unit::Points);
    op.set_embed_page_setup(true);
    op.set_allow_async(true);
    let last = LAST.with_borrow(|l| l.clone());
    let setup = last.as_ref().map_or_else(gtk::PageSetup::new, |l| l.1.clone());
    setup.set_orientation(if w > h { gtk::PageOrientation::Landscape } else { gtk::PageOrientation::Portrait });
    op.set_default_page_setup(Some(&setup));
    // Printed to a file, it is named after the picture, in Documents unless another folder was picked.
    let settings = last.as_ref().map_or_else(gtk::PrintSettings::new, |l| l.0.copy());
    let stem = std::path::Path::new(&name).file_stem().map_or_else(|| name.clone(), |s| s.to_string_lossy().into_owned());
    settings.set(gtk::PRINT_SETTINGS_OUTPUT_BASENAME, Some(&stem));
    if settings.get(gtk::PRINT_SETTINGS_OUTPUT_DIR).is_none() {
        let dir = glib::user_special_dir(glib::UserDirectory::Documents).filter(|d| d.is_dir()).unwrap_or_else(glib::home_dir);
        // A path, not an address: GTK puts the name after it as a path.
        if let Some(dir) = dir.to_str() {
            settings.set(gtk::PRINT_SETTINGS_OUTPUT_DIR, Some(dir));
        }
    }
    op.set_print_settings(Some(&settings));
    op.set_custom_tab_label(Some("Picture"));
    // The dialog takes the tab without holding on to it: it is held here.
    let held: RefCell<Option<gtk::Grid>> = RefCell::default();
    op.connect_create_custom_widget(move |_| {
        let (size, fill) = CHOICE.get();
        let g = gtk::Grid::builder().row_spacing(10).column_spacing(12).margin_top(18).margin_bottom(18).margin_start(18).margin_end(18).build();
        let names: Vec<&str> = SIZES.iter().map(|s| s.0).collect();
        let sizes = bars::drop_down(&names, "How big the picture is printed");
        sizes.set_selected(size as u32);
        let fit = gtk::CheckButton::builder().label("Fit picture to frame").tooltip_text("Fill the size, cutting off what sticks out").active(fill).sensitive(size != OWN).build();
        let own = gtk::Label::builder().label(format!("Its own size is {:.2} × {:.2} in, at {} pixels to an inch.", w as f64 / dpi, h as f64 / dpi, (dpi * 100.0).round() / 100.0)).xalign(0.0).css_classes(["dim"]).build();
        g.attach(&gtk::Label::builder().label("Size").xalign(0.0).build(), 0, 0, 1, 1);
        g.attach(&sizes, 1, 0, 1, 1);
        g.attach(&fit, 1, 1, 1, 1);
        g.attach(&own, 0, 2, 2, 1);
        let f = fit.clone();
        sizes.connect_selected_notify(move |d| {
            let i = d.selected() as usize;
            CHOICE.set((i, CHOICE.get().1));
            f.set_sensitive(i != OWN);
        });
        fit.connect_toggled(|c| CHOICE.set((CHOICE.get().0, c.is_active())));
        held.replace(Some(g.clone()));
        Some(g.upcast())
    });
    // The picture's pixels only once the dialog says to print.
    let f: RefCell<Option<cairo::ImageSurface>> = RefCell::default();
    op.connect_draw_page(move |_, ctx, _| {
        if f.borrow().is_none() {
            f.replace(surface(w, h, &doc.flat().to_pixels()));
        }
        let Some(s) = f.borrow().clone() else { return };
        let (size, fill) = CHOICE.get();
        let ((fx, fy, fw, fh), (x, y, iw, ih)) = place((ctx.width(), ctx.height()), (w as f64, h as f64), dpi, size, fill);
        let cr = ctx.cairo_context();
        let _ = cr.save();
        cr.rectangle(fx, fy, fw, fh);
        cr.clip();
        cr.translate(x, y);
        cr.scale(iw / w as f64, ih / h as f64);
        let _ = cr.set_source_surface(&s, 0.0, 0.0);
        cr.source().set_filter(cairo::Filter::Good);
        let _ = cr.paint();
        let _ = cr.restore();
    });
    let a = app.clone();
    op.connect_done(move |op, result| {
        if result == gtk::PrintOperationResult::Apply {
            if let Some(settings) = op.print_settings() {
                LAST.set(Some((settings, op.default_page_setup())));
            }
        }
        if result == gtk::PrintOperationResult::Error {
            let a = a.clone();
            glib::spawn_future_local(async move {
                crate::dialogs::ask(&a, "Could not print", "The picture could not be printed.", &["OK"]).await;
            });
        }
    });
    if let Err(e) = op.run(gtk::PrintOperationAction::PrintDialog, Some(&app.win)) {
        let a = app.clone();
        let text = e.to_string();
        glib::spawn_future_local(async move {
            crate::dialogs::ask(&a, "Could not print", &text, &["OK"]).await;
        });
    }
}

/// Straight RGBA into what cairo draws: premultiplied, in the machine's own order.
fn surface(w: i32, h: i32, px: &[[u8; 4]]) -> Option<cairo::ImageSurface> {
    let mut s = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    let stride = s.stride() as usize;
    {
        let mut data = s.data().ok()?;
        for (y, row) in px.chunks(w as usize).enumerate() {
            for (x, p) in row.iter().enumerate() {
                let a = p[3] as u32;
                let pre = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                let argb = (a << 24) | ((pre(p[0]) as u32) << 16) | ((pre(p[1]) as u32) << 8) | pre(p[2]) as u32;
                let at = y * stride + x * 4;
                data[at..at + 4].copy_from_slice(&argb.to_ne_bytes());
            }
        }
    }
    s.mark_dirty();
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_goes() {
        // Letter, less margins, upright: a picture 800 × 600 at 96 DPI.
        let page = (540.0, 720.0);
        let ((_, _, fw, fh), (x, _, iw, ih)) = place(page, (800.0, 600.0), 96.0, 0, false);
        assert!((iw - 540.0).abs() < 1e-9 && (ih - 405.0).abs() < 1e-9 && x.abs() < 1e-9 && fw == iw && fh == ih);
        // Its own size: 8.33 × 6.25 in is wider than the paper, so it is made smaller.
        let (_, (_, _, iw, _)) = place(page, (800.0, 600.0), 96.0, OWN, false);
        assert!((iw - 540.0).abs() < 1e-9);
        let (_, (_, _, iw, ih)) = place(page, (300.0, 150.0), 100.0, OWN, false);
        assert!((iw - 216.0).abs() < 1e-9 && (ih - 108.0).abs() < 1e-9);
        // 4 × 6, the picture lying down: a frame 6 in wide; filling it cuts off the sides.
        let ((_, _, fw, fh), (_, _, iw, ih)) = place(page, (800.0, 300.0), 96.0, 3, true);
        assert!((fw - 432.0).abs() < 1e-9 && (fh - 288.0).abs() < 1e-9 && (ih - 288.0).abs() < 1e-9 && iw > fw);
        let (frame, (_, _, iw, ih)) = place(page, (800.0, 300.0), 96.0, 3, false);
        assert!((iw - 432.0).abs() < 1e-9 && (ih - 162.0).abs() < 1e-9 && frame.3 == ih);
    }
}
