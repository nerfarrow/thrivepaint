//! A widget that is nothing but a size and a way to draw itself. The canvas, the icons, the
//! colour wheel and the sliders are all one of these.

use gtk::{glib, prelude::*, subclass::prelude::*};
use std::{cell::Cell, cell::RefCell, rc::Rc};

type Draw = Rc<dyn Fn(&Sheet, &gtk::Snapshot, f32, f32)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Sheet {
        pub draw: RefCell<Option<Draw>>,
        pub size: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sheet {
        const NAME: &'static str = "ThrivePaintSheet";
        type Type = super::Sheet;
        type ParentType = gtk::Widget;

        fn class_init(c: &mut Self::Class) {
            c.set_css_name("sheet");
        }
    }

    impl ObjectImpl for Sheet {}

    impl WidgetImpl for Sheet {
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let (w, h) = self.size.get();
            let n = if o == gtk::Orientation::Horizontal { w } else { h };
            (n, n, -1, -1)
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let me = self.obj();
            let draw = self.draw.borrow().clone();
            if let Some(d) = draw {
                d(&me, s, me.width() as f32, me.height() as f32);
            }
        }
    }
}

glib::wrapper! {
    pub struct Sheet(ObjectSubclass<imp::Sheet>) @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Sheet {
    pub fn new(w: i32, h: i32) -> Sheet {
        let s: Sheet = glib::Object::new();
        s.imp().size.set((w, h));
        s
    }

    pub fn on_draw(&self, f: impl Fn(&Sheet, &gtk::Snapshot, f32, f32) + 'static) {
        self.imp().draw.replace(Some(Rc::new(f)));
        self.queue_draw();
    }

    pub fn resize_to(&self, w: i32, h: i32) {
        if self.imp().size.replace((w, h)) != (w, h) {
            self.queue_resize();
        }
    }
}
