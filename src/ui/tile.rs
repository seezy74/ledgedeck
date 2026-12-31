//! A key: symbol, label and, if it has to be held, a ring showing progress.
//! A failed action replaces symbol and label for a moment.

use std::time::Duration;

use gtk::glib;
use gtk::pango::EllipsizeMode;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::symbol::symbol;
use super::touch::PRESSED;
use crate::config::Key;
use crate::fl;

/// Edge length of a tile in logical pixels.
pub const SIZE: i32 = 154;
const WARNING_ICON: &str = "dialog-warning-symbolic";
const FAILURE_SHOWN: Duration = Duration::from_secs(2);

glib::wrapper! {
    pub struct Tile(ObjectSubclass<imp::Tile>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Tile {
    pub fn new(key: &Key) -> Self {
        let tile: Self = glib::Object::builder()
            .property("orientation", gtk::Orientation::Vertical)
            .build();
        tile.add_css_class("tile");
        tile.set_size_request(SIZE, SIZE);
        tile.set_overflow(gtk::Overflow::Hidden);

        let theme = gtk::IconTheme::for_display(&tile.display());
        let symbol = symbol(&key.icon, &theme);
        let warning = gtk::Image::from_icon_name(WARNING_ICON);
        warning.add_css_class("symbolic");
        warning.set_visible(false);
        for widget in [&symbol, warning.upcast_ref()] {
            widget.set_vexpand(true);
            widget.set_valign(gtk::Align::End);
        }
        let label = gtk::Label::builder()
            .label(&key.label)
            .ellipsize(EllipsizeMode::End)
            .single_line_mode(true)
            // Keeps a long text from asking for more room than the tile has.
            .max_width_chars(1)
            .hexpand(true)
            .vexpand(true)
            .valign(gtk::Align::Start)
            .build();
        tile.append(&symbol);
        tile.append(&warning);
        tile.append(&label);
        let parts = imp::Parts {
            symbol,
            warning: warning.upcast(),
            label,
            text: key.label.clone(),
        };
        tile.imp().parts.set(parts).expect("set once");

        if key.hold {
            tile.connect_css_classes_notify(|tile| {
                tile.imp().set_filling(tile, tile.has_css_class(PRESSED));
            });
        }
        tile
    }

    /// Says for two seconds that the action has not worked, counted from the
    /// latest failure.
    pub fn show_failure(&self) {
        self.set_failed(true);
        let tile = self.downgrade();
        let timer = glib::timeout_add_local_once(FAILURE_SHOWN, move || {
            if let Some(tile) = tile.upgrade() {
                tile.imp().recovery.take();
                tile.set_failed(false);
            }
        });
        if let Some(earlier) = self.imp().recovery.replace(Some(timer)) {
            earlier.remove();
        }
    }

    fn set_failed(&self, failed: bool) {
        let Some(parts) = self.imp().parts.get() else {
            return;
        };
        parts.symbol.set_visible(!failed);
        parts.warning.set_visible(failed);
        if failed {
            parts.label.set_label(&fl!("key-failed"));
            self.add_css_class("failed");
        } else {
            parts.label.set_label(&parts.text);
            self.remove_css_class("failed");
        }
    }
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use gtk::{graphene, gsk};

    use super::super::gesture::HOLD;
    use super::*;

    const RING_WIDTH: f32 = 4.0;
    /// Matches the rounding of `.tile` in style.css.
    const RADIUS: f32 = 20.0;

    #[derive(Debug)]
    pub struct Parts {
        pub symbol: gtk::Widget,
        pub warning: gtk::Widget,
        pub label: gtk::Label,
        /// The configured label.
        pub text: String,
    }

    #[derive(Default)]
    pub struct Tile {
        pub parts: OnceCell<Parts>,
        /// Ends the display of a failure.
        pub recovery: RefCell<Option<glib::SourceId>>,
        /// Between 0 and 1.
        progress: Cell<f64>,
        tick: RefCell<Option<gtk::TickCallbackId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Tile {
        const NAME: &'static str = "LedgeDeckTile";
        type Type = super::Tile;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for Tile {}

    impl WidgetImpl for Tile {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);
            let tile = self.obj();
            let progress = self.progress.get();
            if progress > 0.0
                && let Some(bounds) = tile.compute_bounds(&*tile)
                && let Some(ring) = ring(&bounds, progress as f32)
            {
                snapshot.append_stroke(&ring, &gsk::Stroke::new(RING_WIDTH), &tile.color());
            }
        }
    }

    impl BoxImpl for Tile {}

    impl Tile {
        pub fn set_filling(&self, tile: &super::Tile, filling: bool) {
            if filling == self.tick.borrow().is_some() {
                return;
            }
            if let Some(tick) = self.tick.take() {
                tick.remove();
                self.progress.set(0.0);
                tile.queue_draw();
                return;
            }
            let start = Cell::new(None);
            let tick = tile.add_tick_callback(move |tile, clock| {
                let now = clock.frame_time();
                let start = start.get().unwrap_or_else(|| {
                    start.set(Some(now));
                    now
                });
                let progress = (now - start) as f64 / HOLD.as_micros() as f64;
                tile.imp().progress.set(progress.min(1.0));
                tile.queue_draw();
                glib::ControlFlow::Continue
            });
            self.tick.replace(Some(tick));
        }
    }

    /// Along the edge of the tile, clockwise from the middle of the top.
    fn ring(bounds: &graphene::Rect, progress: f32) -> Option<gsk::Path> {
        let inset = RING_WIDTH / 2.0;
        let (left, top) = (bounds.x() + inset, bounds.y() + inset);
        let right = bounds.x() + bounds.width() - inset;
        let bottom = bounds.y() + bounds.height() - inset;
        let radius = RADIUS - inset;
        let middle = f32::midpoint(left, right);

        let outline = gsk::PathBuilder::new();
        outline.move_to(middle, top);
        outline.html_arc_to(right, top, right, bottom, radius);
        outline.html_arc_to(right, bottom, left, bottom, radius);
        outline.html_arc_to(left, bottom, left, top, radius);
        outline.html_arc_to(left, top, middle, top, radius);
        outline.line_to(middle, top);
        let outline = outline.to_path();
        if progress >= 1.0 {
            return Some(outline);
        }

        let measure = gsk::PathMeasure::new(&outline);
        let start = measure.point(0.0)?;
        let end = measure.point(progress * measure.length())?;
        let part = gsk::PathBuilder::new();
        part.add_segment(&outline, &start, &end);
        Some(part.to_path())
    }
}
