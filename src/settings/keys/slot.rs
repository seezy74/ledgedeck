//! A place on the grid: a key as the deck draws it, the plus for a new one, or
//! nothing.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::grid::TILE;
use crate::config::Key;
use crate::fl;

/// Beside a label, on a key as large as on the deck.
const MARGIN: f64 = 6.0;
/// How large a label is compared to the deck, if the key has room for it.
const TEXT: f64 = 0.76;
/// A long one becomes smaller instead of being cut, but not smaller than this.
const SMALLEST_TEXT: f64 = 0.64;

/// The size of a label that is `width` wide on the deck. `scale` is that of the
/// key, and what fits there fits here.
fn text_scale(width: f64, room: f64, scale: f64) -> f64 {
    let (smallest, normal) = (scale.max(SMALLEST_TEXT), scale.max(TEXT));
    let fitting = room / width;
    // In a very small key it would be cut all the same.
    if fitting < smallest && scale < SMALLEST_TEXT {
        return normal;
    }
    fitting.clamp(smallest, normal)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Content {
    #[default]
    Empty,
    /// The place where a new key comes.
    Add,
    Key {
        key: Key,
        problem: Option<String>,
    },
}

glib::wrapper! {
    pub struct Slot(ObjectSubclass<imp::Slot>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Slot {
    fn default() -> Self {
        glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Option)
            .build()
    }
}

impl Slot {
    pub fn content(&self) -> Content {
        self.imp().content.borrow().clone()
    }

    pub fn show_content(&self, content: Content, theme: &gtk::IconTheme) {
        self.imp().show(content, theme);
    }
}

mod imp {
    use std::cell::{OnceCell, RefCell};

    use gtk::accessible::Property;
    use gtk::pango::EllipsizeMode;
    use gtk::{graphene, gsk};

    use super::*;
    use crate::ui::set_class;
    use crate::ui::symbol::symbol;

    #[derive(Default)]
    pub struct Slot {
        pub content: RefCell<Content>,
        symbol: RefCell<Option<gtk::Widget>>,
        label: OnceCell<gtk::Label>,
        warning: OnceCell<gtk::Image>,
        /// The label or whatever else there is to say.
        name: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Slot {
        const NAME: &'static str = "LedgeDeckSlot";
        type Type = super::Slot;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("key");
        }
    }

    impl ObjectImpl for Slot {
        fn constructed(&self) {
            self.parent_constructed();
            let slot = self.obj();
            slot.set_overflow(gtk::Overflow::Hidden);
            slot.add_css_class("empty");
            let label = gtk::Label::builder()
                .ellipsize(EllipsizeMode::End)
                .single_line_mode(true)
                .visible(false)
                .build();
            label.set_parent(&*slot);
            let warning = gtk::Image::from_icon_name("dialog-warning-symbolic");
            warning.add_css_class("warning");
            warning.set_visible(false);
            warning.set_parent(&*slot);
            self.label.set(label).expect("set once");
            self.warning.set(warning).expect("set once");
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Slot {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // The board says how large it is.
            (0, TILE as i32, -1, -1)
        }

        /// Only where there is something that cannot be read anyway.
        fn query_tooltip(&self, _x: i32, _y: i32, _keyboard: bool, tip: &gtk::Tooltip) -> bool {
            let label = self.label.get().expect("built");
            let name = self.name.borrow();
            let is_cut = label.layout().is_ellipsized();
            tip.set_text(Some(&name));
            is_cut || label.label() != *name
        }

        /// Symbol and label are as large as on the deck and are then scaled, so
        /// everything has the same proportions there and here.
        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            // Without the border.
            let scale = f64::from(width + 2) / TILE;
            let natural = |widget: &gtk::Widget| {
                let (_, width, ..) = widget.measure(gtk::Orientation::Horizontal, -1);
                let (_, height, ..) = widget.measure(gtk::Orientation::Vertical, width);
                (width, height)
            };
            let place = |widget: &gtk::Widget, size: (i32, i32), at: (f64, f64), scale: f64| {
                let at = graphene::Point::new(at.0 as f32, at.1 as f32);
                let transform = gsk::Transform::new()
                    .translate(&at)
                    .scale(scale as f32, scale as f32);
                widget.allocate(size.0, size.1, -1, Some(transform));
            };
            let middle = f64::from(width) / 2.0;
            let is_add = *self.content.borrow() == Content::Add;
            if let Some(symbol) = self.symbol.borrow().as_ref() {
                let (width, height) = natural(symbol);
                let bottom = if is_add {
                    middle + scale * f64::from(height) / 2.0
                } else {
                    scale * 94.0
                };
                let left = middle - scale * f64::from(width) / 2.0;
                let top = bottom - scale * f64::from(height);
                place(symbol, (width, height), (left, top), scale);
            }
            let label = self.label.get().expect("built").upcast_ref();
            if gtk::prelude::WidgetExt::is_visible(label) {
                let (wanted, height) = natural(label);
                let margin = MARGIN * scale;
                let room = f64::from(width) - 2.0 * margin;
                let text = text_scale(f64::from(wanted), room, scale);
                // Not a pixel less because of rounding.
                let room = (room / text + 0.01) as i32;
                place(label, (room, height), (margin, scale * 106.0), text);
            }
            let warning = self.warning.get().expect("built").upcast_ref();
            if gtk::prelude::WidgetExt::is_visible(warning) {
                let (size, _) = natural(warning);
                let left = f64::from(width - size - 4);
                place(warning, (size, size), (left, 4.0), 1.0);
            }
        }
    }

    impl Slot {
        pub fn show(&self, content: Content, theme: &gtk::IconTheme) {
            if *self.content.borrow() == content && self.symbol.borrow().is_some() {
                return;
            }
            let slot = self.obj();
            let icon = |content: &Content| match content {
                Content::Empty => None,
                Content::Add => Some("list-add-symbolic".to_owned()),
                Content::Key { key, .. } => Some(key.icon.clone()),
            };
            let new = icon(&content);
            if icon(&self.content.borrow()) != new || self.symbol.borrow().is_none() {
                let new = new.map(|icon| symbol(&icon, theme));
                if let Some(new) = &new {
                    new.insert_before(&*slot, slot.first_child().as_ref());
                }
                if let Some(old) = self.symbol.replace(new) {
                    old.unparent();
                }
            }
            set_class(&*slot, "empty", content == Content::Empty);
            set_class(&*slot, "add", content == Content::Add);
            let (label, problem) = match &content {
                Content::Key { key, problem } => (key.label.as_str(), problem.as_deref()),
                _ => ("", None),
            };
            let text = self.label.get().expect("built");
            text.set_label(label);
            text.set_visible(matches!(content, Content::Key { .. }));
            let warning = self.warning.get().expect("built");
            warning.set_visible(problem.is_some());
            let name = match (&content, problem) {
                (Content::Add, _) => fl!("key-add"),
                (_, Some(problem)) => format!("{label}: {problem}"),
                _ => label.to_owned(),
            };
            slot.update_property(&[Property::Label(&name)]);
            slot.set_has_tooltip(!name.is_empty());
            self.name.replace(name);
            self.content.replace(content);
            slot.queue_allocate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_label_becomes_smaller_before_it_is_cut() {
        // Between the border and the padding of a tile, see data/style.css.
        const DECK: f64 = 134.0;
        // Keys as they are in the usual window and in the smallest.
        for key in [101.0, 70.0] {
            let scale = key / TILE;
            let room = key - 2.0 - 2.0 * MARGIN * scale;
            assert_eq!(text_scale(50.0, room, scale), TEXT);
            let edge = text_scale(room / 0.7, room, scale);
            assert!((edge - 0.7).abs() < 1e-9, "{edge}");
        }
        // It is cut anyway, so it can as well be easy to read.
        assert_eq!(text_scale(130.0, 62.0, 70.0 / TILE), TEXT);
        // Whatever the deck shows is shown here as well.
        let (scale, room) = (101.0 / TILE, 91.0);
        assert!(DECK * text_scale(DECK, room, scale) <= room);
        // A large key is like that on the deck.
        assert_eq!(text_scale(50.0, 146.0, 0.95), 0.95);
        assert_eq!(text_scale(1000.0, 146.0, 0.95), 0.95);
    }
}
