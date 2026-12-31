//! The settings window, a program of its own: `ledgedeck settings`. It touches
//! the deck only through `config.toml`.
//!
//! [`store`] holds the configuration and its history, [`session`] writes and
//! reads the file, [`window`] is the frame. What the user edits are the areas in
//! it; see [`area`] for how they work with the rest.

pub mod area;
pub mod connections;
pub mod home;
pub mod keys;
mod search;
pub mod session;
pub mod store;
mod title;
pub mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use anyhow::{Context, anyhow};
use gtk::{gdk, gio, glib};
use libadwaita as adw;

use self::session::Session;
use self::window::Window;
use crate::config::{self, ConfigError};
use crate::fl;
use crate::i18n::{Language, language};
use crate::ui;
use crate::ui::theme::{Look, Theme};

const APP_ID: &str = "io.github.seezy74.LedgeDeck.Settings";
const LOOK: Look = Look {
    sheet: include_str!("../../data/settings.css"),
    scope: ":root",
    priority: gtk::STYLE_PROVIDER_PRIORITY_USER + 3,
};
/// Where libadwaita keeps its own style sheet.
const ADWAITA: &str = "/org/gnome/Adwaita/styles/gtk.css";

/// Shows the window until the user closes it. If there is one already, that one
/// comes to the front instead.
pub fn run(config: PathBuf, colours: PathBuf) -> anyhow::Result<()> {
    // Without the bus GApplication would take every instance for the only one.
    let bus = ui::session_bus()?;
    if !ui::is_running(&bus, APP_ID)? {
        // Otherwise GTK ends the program with a message of its own.
        choose_language_of_gtk();
        gtk::init().map_err(|_| anyhow!(fl!("settings-need-display")))?;
    }
    let app = adw::Application::new(Some(APP_ID), gio::ApplicationFlags::empty());
    app.register(gio::Cancellable::NONE)?;
    if app.is_remote() {
        app.run_with_args::<&str>(&[]);
        return Ok(());
    }

    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    let display = gdk::Display::default().with_context(|| fl!("no-display-connection"))?;
    let _theme = Theme::install(&display, colours, LOOK);
    keep_out_user_style(&display);
    let content = config::load_or_create(&config).unwrap_or_else(|error| {
        Err(ConfigError {
            line: None,
            reason: format!("{error:#}"),
        })
    });
    let (sender, events) = async_channel::unbounded();
    let _watch = config::watch(config.clone(), sender).inspect_err(|error| {
        let error = format!("{error:#}");
        tracing::warn!("{}", fl!("config-changes-unseen", error = error));
    });
    let session = Session::new(config, content);
    let reader = session.clone();
    glib::spawn_future_local(async move {
        // What the event says may be older than an own write.
        while events.recv().await.is_ok() {
            reader.read_again();
        }
    });

    let window: RefCell<Option<Rc<Window>>> = RefCell::default();
    app.connect_activate(move |app| {
        let mut window = window.borrow_mut();
        let window = window.get_or_insert_with(|| Window::new(app, session.clone()));
        window.present();
    });
    app.run_with_args::<&str>(&[]);
    Ok(())
}

/// GTK and libadwaita have a few texts of their own, such as the names of keys in a
/// menu, and in more languages than this program. If that speaks English only for
/// want of something better, so must they. Names of programs still come in the
/// user's language: GLib finds that in the environment.
fn choose_language_of_gtk() {
    gtk::disable_setlocale();
    // SAFETY: valid strings, and nobody else changes the locale or keeps a pointer
    // into it. GTK would do the same at this point.
    unsafe {
        libc::setlocale(libc::LC_ALL, c"".as_ptr());
        if language() == Language::En {
            // Their texts are English in the code.
            libc::setlocale(libc::LC_MESSAGES, c"C".as_ptr());
        }
    }
}

/// The user's gtk.css counts more than libadwaita, and any rule in it could make
/// the window unreadable. So everything is taken back above it, and the sheet of
/// libadwaita comes once more on top of that.
fn keep_out_user_style(display: &gdk::Display) {
    let exists = gio::resources_lookup_data(ADWAITA, gio::ResourceLookupFlags::NONE).is_ok();
    if !exists {
        tracing::warn!("{}", fl!("settings-no-style"));
        return;
    }
    let nothing = gtk::CssProvider::new();
    nothing.load_from_string("* { all: unset; }");
    let adwaita = gtk::CssProvider::new();
    adwaita.set_prefers_color_scheme(gtk::InterfaceColorScheme::Dark);
    if let Some(settings) = gtk::Settings::default() {
        settings
            .bind_property("gtk-interface-contrast", &adwaita, "prefers-contrast")
            .sync_create()
            .build();
    }
    adwaita.load_from_resource(ADWAITA);
    let user = gtk::STYLE_PROVIDER_PRIORITY_USER;
    gtk::style_context_add_provider_for_display(display, &nothing, user + 1);
    gtk::style_context_add_provider_for_display(display, &adwaita, user + 2);
}
