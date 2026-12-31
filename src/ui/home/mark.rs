//! Small symbols next to a text, so that no state is told by words alone.

use std::cell::Cell;

use gtk::prelude::*;

use crate::ui::{set_class, svg};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Warning,
    Spinner,
    /// Filled means on, as with the lights.
    On,
    Off,
}

pub struct Badge {
    image: gtk::Image,
    shown: Cell<Option<Mark>>,
}

impl Badge {
    pub fn new(size: i32) -> Self {
        let image = gtk::Image::builder()
            .css_classes(["mark"])
            .pixel_size(size)
            .visible(false)
            .build();
        Self {
            image,
            shown: Cell::default(),
        }
    }

    pub fn widget(&self) -> &gtk::Image {
        &self.image
    }

    pub fn show(&self, mark: Option<Mark>) {
        if self.shown.replace(mark) == mark {
            return;
        }
        if let Some(mark) = mark {
            self.image.set_paintable(Some(&svg(match mark {
                Mark::Warning => include_bytes!("../../../data/icons/warning.svg"),
                Mark::Spinner => include_bytes!("../../../data/icons/spinner.svg"),
                Mark::On => include_bytes!("../../../data/icons/state-on.svg"),
                Mark::Off => include_bytes!("../../../data/icons/state-off.svg"),
            })));
        }
        self.image.set_visible(mark.is_some());
        set_class(&self.image, "spinner", mark == Some(Mark::Spinner));
        set_class(&self.image, "active", mark == Some(Mark::On));
    }
}
