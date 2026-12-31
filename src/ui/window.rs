//! The deck's place on the screen.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::gdk;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use super::gesture::{Kind, Outcome};
use super::touch::TouchInput;
use super::{HEIGHT, WIDTH, debug};
use crate::fl;
use crate::hypr::DECK_MODEL;

/// Delay before showing a window again that the compositor has closed.
const REOPEN: Duration = Duration::from_secs(1);

/// The deck and, while it is hidden, the tab that brings it back. Both exist
/// only on the Xeneon Edge and never move to another monitor.
#[derive(Clone)]
pub struct Windows(Rc<Inner>);

struct Inner {
    deck: gtk::Window,
    tab: gtk::Window,
    display: gdk::Display,
    monitor: RefCell<Option<gdk::Monitor>>,
    hidden: Cell<bool>,
}

impl Windows {
    pub fn new(display: &gdk::Display, touch: &TouchInput) -> Self {
        let deck = window(touch, &[Edge::Top, Edge::Bottom, Edge::Left, Edge::Right]);
        deck.add_css_class("deck");
        deck.set_default_size(WIDTH, HEIGHT);
        let tab = window(touch, &[Edge::Bottom]);
        tab.add_css_class("tab-window");

        let windows = Self(Rc::new(Inner {
            deck,
            tab,
            display: display.clone(),
            monitor: RefCell::default(),
            hidden: Cell::default(),
        }));
        let handle = windows.clone();
        windows.0.tab.set_child(Some(&tab_handle(touch, move || {
            handle.set_hidden(false);
        })));

        for window in [&windows.0.deck, &windows.0.tab] {
            let handle = windows.clone();
            window.connect_close_request(move |window| {
                window.set_visible(false);
                let handle = handle.clone();
                glib::timeout_add_local_once(REOPEN, move || handle.update());
                glib::Propagation::Stop
            });
        }
        let monitors = display.monitors();
        windows.follow_models(&monitors, 0, monitors.n_items());
        let handle = windows.clone();
        monitors.connect_items_changed(move |monitors, position, _, added| {
            handle.follow_models(monitors, position, added);
            handle.update();
        });
        if find_monitor(display).is_none() {
            tracing::info!("{}", fl!("edge-waiting"));
        }
        windows
    }

    /// GDK lists a new monitor first and learns its model later.
    fn follow_models(&self, monitors: &gio::ListModel, position: u32, added: u32) {
        for index in position..position + added {
            if let Some(monitor) = monitors.item(index).and_downcast::<gdk::Monitor>() {
                let handle = self.clone();
                monitor.connect_model_notify(move |_| handle.update());
            }
        }
    }

    pub fn set_content(&self, content: &impl IsA<gtk::Widget>) {
        self.0.deck.set_child(Some(content));
    }

    pub fn set_hidden(&self, hidden: bool) {
        self.0.hidden.set(hidden);
        self.update();
    }

    pub fn toggle(&self) {
        self.set_hidden(!self.0.hidden.get());
    }

    /// Shows what belongs on the monitor, or nothing if it is not there.
    pub fn update(&self) {
        let inner = &self.0;
        let monitor = find_monitor(&inner.display);
        if *inner.monitor.borrow() != monitor {
            let message = if monitor.is_some() {
                fl!("edge-found")
            } else {
                fl!("edge-removed")
            };
            tracing::info!("{message}");
            for window in [&inner.deck, &inner.tab] {
                window.set_visible(false);
                if !debug::plain_windows() {
                    window.set_monitor(monitor.as_ref());
                }
            }
            inner.monitor.replace(monitor.clone());
        }
        let hidden = inner.hidden.get();
        inner.deck.set_visible(monitor.is_some() && !hidden);
        inner.tab.set_visible(monitor.is_some() && hidden);
    }
}

fn find_monitor(display: &gdk::Display) -> Option<gdk::Monitor> {
    display
        .monitors()
        .iter::<gdk::Monitor>()
        .flatten()
        .find(|monitor| {
            debug::plain_windows()
                || monitor
                    .model()
                    .is_some_and(|model| model.contains(DECK_MODEL))
        })
}

fn window(touch: &TouchInput, anchors: &[Edge]) -> gtk::Window {
    let window = gtk::Window::builder()
        .css_classes(["ledgedeck"])
        .decorated(false)
        .build();
    if !debug::plain_windows() {
        window.init_layer_shell();
        window.set_namespace(Some("ledgedeck"));
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(-1);
        window.set_respect_close(true);
        for edge in anchors {
            window.set_anchor(*edge, true);
        }
    }
    touch.attach(&window);
    window
}

/// The small tab at the bottom edge.
fn tab_handle(touch: &TouchInput, show_deck: impl Fn() + 'static) -> gtk::Box {
    let tab = gtk::Box::builder().css_classes(["tab"]).build();
    let icon = gtk::Image::from_icon_name("go-up-symbolic");
    icon.set_hexpand(true);
    tab.append(&icon);
    touch.add_target(&tab, Kind::Key { hold: false }, move |outcome| {
        if outcome == Outcome::Tap {
            show_deck();
        }
        None
    });
    tab
}
