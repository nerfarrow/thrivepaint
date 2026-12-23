//! Lines that wrap: a row of controls going on below when the width runs out, each control as wide
//! as itself (GTK's flow box makes columns of them).

use gtk::{glib, prelude::*, subclass::prelude::*};

const GAP: i32 = 10;
const LINE_GAP: i32 = 6;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Wrap;

    #[glib::object_subclass]
    impl ObjectSubclass for Wrap {
        const NAME: &'static str = "ThrivePaintWrap";
        type Type = super::Wrap;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Wrap {}

    impl LayoutManagerImpl for Wrap {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, w: &gtk::Widget, o: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let sizes = shown(w);
            if o == gtk::Orientation::Horizontal {
                // At least the widest of them, at best all on one line.
                let least = sizes.iter().map(|s| s.0).max().unwrap_or(0);
                let all = sizes.iter().map(|s| s.0).sum::<i32>() + GAP * (sizes.len() as i32 - 1).max(0);
                (least, all.max(least), -1, -1)
            } else {
                let l = lines(&sizes, if for_size < 0 { i32::MAX } else { for_size });
                let h = l.iter().map(|l| l.1).sum::<i32>() + LINE_GAP * (l.len() as i32 - 1).max(0);
                (h, h, -1, -1)
            }
        }

        fn allocate(&self, w: &gtk::Widget, width: i32, _: i32, _: i32) {
            let kids: Vec<gtk::Widget> = children(w);
            let sizes = shown(w);
            let mut y = 0;
            let mut at = 0;
            for (n, h) in lines(&sizes, width) {
                let mut x = 0;
                for (k, s) in kids[at..at + n].iter().zip(&sizes[at..at + n]) {
                    k.size_allocate(&gtk::Allocation::new(x, y + (h - s.1) / 2, s.0.min(width), s.1), -1);
                    x += s.0 + GAP;
                }
                at += n;
                y += h + LINE_GAP;
            }
        }
    }

    /// The children that show.
    fn children(w: &gtk::Widget) -> Vec<gtk::Widget> {
        std::iter::successors(w.first_child(), |c| c.next_sibling()).filter(|c| c.should_layout()).collect()
    }

    /// How wide and high each of them would be.
    fn shown(w: &gtk::Widget) -> Vec<(i32, i32)> {
        children(w)
            .iter()
            .map(|c| {
                let wide = c.measure(gtk::Orientation::Horizontal, -1).1;
                (wide, c.measure(gtk::Orientation::Vertical, wide).1)
            })
            .collect()
    }

    /// How many go on each line, and how high it is.
    fn lines(sizes: &[(i32, i32)], width: i32) -> Vec<(usize, i32)> {
        let mut out: Vec<(usize, i32)> = vec![];
        let mut x = 0;
        for s in sizes {
            match out.last_mut() {
                Some(l) if x + GAP + s.0 <= width => {
                    l.0 += 1;
                    l.1 = l.1.max(s.1);
                    x += GAP + s.0;
                }
                _ => {
                    out.push((1, s.1));
                    x = s.0;
                }
            }
        }
        out
    }
}

glib::wrapper! {
    pub struct Wrap(ObjectSubclass<imp::Wrap>) @extends gtk::LayoutManager;
}

/// A box whose children wrap.
pub fn wrapping() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.set_layout_manager(Some(glib::Object::new::<Wrap>()));
    b
}
