//! The brightness as a coloured part of the tile behind its text.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

glib::wrapper! {
    /// Fills itself from the left with its CSS colour.
    pub struct Fill(ObjectSubclass<imp::Fill>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Fill {
    pub fn new() -> Self {
        let fill: Self = glib::Object::new();
        fill.add_css_class("fill");
        fill
    }

    pub fn set_percent(&self, percent: u8) {
        if self.imp().percent.replace(percent) != percent {
            self.queue_draw();
        }
    }
}

mod imp {
    use std::cell::Cell;

    use gtk::graphene;

    use super::*;

    #[derive(Default)]
    pub struct Fill {
        pub percent: Cell<u8>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fill {
        const NAME: &'static str = "LedgeDeckFill";
        type Type = super::Fill;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Fill {}

    impl WidgetImpl for Fill {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let fill = self.obj();
            let width = fill.width() as f32 * f32::from(self.percent.get()) / 100.0;
            if width > 0.0 {
                let area = graphene::Rect::new(0.0, 0.0, width, fill.height() as f32);
                snapshot.append_color(&fill.color(), &area);
            }
        }
    }
}
