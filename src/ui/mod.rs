//! The user interface. Knows no protocols; it only receives [`Event`]s and
//! hands commands to the [`Backend`].

mod debug;
mod discord;
pub mod gesture;
pub(crate) mod home;
mod media;
mod pages;
mod picture;
pub mod status;
pub(crate) mod symbol;
pub(crate) mod theme;
mod tile;
mod touch;
mod volume;
mod watchdog;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::{Context, anyhow, bail};
use async_channel::Receiver;
use gtk::gdk;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

use self::discord::VoiceTiles;
use self::home::HomeZone;
use self::media::MediaCard;
use self::pages::Pages;
use self::status::StatusAction;
use self::theme::{Look, Theme};
use self::touch::TouchInput;
use self::watchdog::{Verdict, Watchdog};
use self::window::Windows;
use crate::backend::Backend;
use crate::config::{self, Config, ConfigError};
use crate::discord::DiscordState;
use crate::fl;
use crate::i18n::language;
use crate::pulse;
use crate::state::{Event, Link};

pub const APP_ID: &str = "io.github.seezy74.LedgeDeck";
const LOOK: Look = Look {
    sheet: include_str!("../../data/style.css"),
    scope: ".ledgedeck",
    priority: gtk::STYLE_PROVIDER_PRIORITY_USER + 1,
};
const TOGGLE: &str = "toggle";
/// Carries the application ID the new login belongs to.
const DISCORD_LOGIN: &str = "discord-login";
/// Carries the address the new token belongs to.
const HOME_ASSISTANT_LOGIN: &str = "home-assistant-login";

/// The Xeneon Edge in logical pixels.
const WIDTH: i32 = 1920;
const HEIGHT: i32 = 540;
/// Around the deck and between its zones.
const MARGIN: i32 = 16;
/// Between tiles.
const GAP: i32 = 12;
/// Width of the left and the right zone; the pages take the rest.
const SIDE: i32 = 436;

/// Claims the application ID and the display, so that nothing else has to begin
/// before both are certain. `None` if a running instance has the ID; that one
/// then shows its deck.
pub fn claim() -> anyhow::Result<Option<gtk::Application>> {
    // Without the bus GApplication would take every instance for the only one.
    let bus = session_bus()?;
    if !is_running(&bus, APP_ID)? {
        // Otherwise GTK ends the program with a message of its own.
        gtk::init().map_err(|_| anyhow!(fl!("no-display")))?;
    }
    let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::empty());
    app.register(gio::Cancellable::NONE)?;
    if app.is_remote() {
        app.run_with_args::<&str>(&[]);
        return Ok(None);
    }
    if !debug::plain_windows() && !gtk4_layer_shell::is_supported() {
        bail!(fl!("no-layers"));
    }
    Ok(Some(app))
}

pub(crate) fn session_bus() -> anyhow::Result<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .with_context(|| fl!("no-session-bus"))
}

/// Whether an application has this ID.
pub(crate) fn is_running(bus: &gio::DBusConnection, id: &str) -> anyhow::Result<bool> {
    let reply = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(id,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    );
    let (running,) = reply
        .with_context(|| fl!("session-bus-silent"))?
        .get()
        .with_context(|| fl!("session-bus-unclear"))?;
    Ok(running)
}

/// Runs the user interface until the application quits.
pub fn run(
    app: &gtk::Application,
    config: Result<Config, ConfigError>,
    events: Receiver<Event>,
    backend: Backend,
    colours: PathBuf,
) -> anyhow::Result<()> {
    let display = gdk::Display::default().with_context(|| fl!("no-display-connection"))?;
    let _theme = Theme::install(&display, colours, LOOK);
    // Owned by this function: the widgets refer to the deck only weakly, and the
    // event loop below ends early if nobody sends events.
    let deck = Rc::new(Deck::new(&display, backend.clone()));
    deck.configure(config);
    if let Some(page) = debug::page() {
        deck.pages.show(page);
    }

    let toggle = gio::SimpleAction::new(TOGGLE, None);
    let windows = deck.windows.clone();
    toggle.connect_activate(move |_, _| windows.toggle());
    app.add_action(&toggle);
    app.add_action(deck.status.action());
    let handle = backend.clone();
    app.add_action(&login_action(DISCORD_LOGIN, move |client_id| {
        handle.discord_login(client_id);
    }));
    app.add_action(&login_action(HOME_ASSISTANT_LOGIN, move |url| {
        backend.home_assistant_login(url);
    }));
    let windows = deck.windows.clone();
    app.connect_activate(move |_| windows.set_hidden(false));

    let receiver = deck.clone();
    glib::spawn_future_local(async move {
        while let Ok(event) = events.recv().await {
            receiver.handle(event);
        }
    });
    let watched = Rc::downgrade(&deck);
    glib::timeout_add_local(pulse::INTERVAL, move || {
        let Some(deck) = watched.upgrade() else {
            return glib::ControlFlow::Break;
        };
        deck.check_backend();
        glib::ControlFlow::Continue
    });
    // Keeps the application alive while the monitor is unplugged.
    let _hold = app.hold();
    app.run_with_args::<&str>(&[]);
    Ok(())
}

/// How `ledgedeck setup` tells the running instance about a new login.
fn login_action(name: &str, login: impl Fn(String) + 'static) -> gio::SimpleAction {
    let action = gio::SimpleAction::new(name, Some(&String::static_variant_type()));
    action.connect_activate(move |_, subject| {
        if let Some(subject) = subject.and_then(glib::Variant::get) {
            login(subject);
        }
    });
    action
}

/// Toggles the deck of the running instance.
pub fn toggle() -> anyhow::Result<()> {
    if !activate(TOGGLE, None)? {
        bail!(fl!("not-running"));
    }
    Ok(())
}

/// Lets the running instance use a new login for this application. `false` if
/// there is no running instance.
pub fn discord_login(client_id: &str) -> anyhow::Result<bool> {
    activate(DISCORD_LOGIN, Some(client_id.to_variant()))
}

/// The same for a new token for Home Assistant at this address.
pub fn home_assistant_login(url: &str) -> anyhow::Result<bool> {
    activate(HOME_ASSISTANT_LOGIN, Some(url.to_variant()))
}

/// Whether the running deck uses the new login already, for the user.
pub fn about_login(informed: anyhow::Result<bool>) -> String {
    match informed {
        Ok(true) => fl!("login-used-now"),
        Ok(false) => fl!("login-used-later"),
        Err(error) => fl!("login-not-passed-on", error = format!("{error:#}")),
    }
}

/// Where GApplication exports the actions.
pub fn object_path() -> String {
    format!("/{}", APP_ID.replace('.', "/"))
}

/// Activates an action of the running instance. `false` if there is none.
fn activate(action: &str, parameter: Option<glib::Variant>) -> anyhow::Result<bool> {
    let bus = session_bus()?;
    let platform_data = glib::VariantDict::new(None).end();
    let parameters = glib::Variant::tuple_from_iter([
        action.to_variant(),
        glib::Variant::array_from_iter::<glib::Variant>(
            parameter.map(|value| glib::Variant::from_variant(&value)),
        ),
        platform_data,
    ]);
    // Asked directly instead of through GApplication: this way it is certain
    // that the running instance has received it.
    let reply = bus.call_sync(
        Some(APP_ID),
        &object_path(),
        "org.gtk.Actions",
        "Activate",
        Some(&parameters),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
        gio::Cancellable::NONE,
    );
    match reply {
        Ok(_) => Ok(true),
        // Which of the two comes back depends on the bus implementation.
        Err(error)
            if error.matches(gio::DBusError::NameHasNoOwner)
                || error.matches(gio::DBusError::ServiceUnknown) =>
        {
            Ok(false)
        }
        Err(error) => Err(error).with_context(|| fl!("no-answer-from-deck")),
    }
}

/// Everything visible.
struct Deck {
    backend: Backend,
    watchdog: RefCell<Watchdog>,
    windows: Windows,
    pages: Pages,
    voice: VoiceTiles,
    media: MediaCard,
    home: HomeZone,
    status: StatusAction,
}

impl Deck {
    fn new(display: &gdk::Display, backend: Backend) -> Self {
        let touch = TouchInput::new(backend.clone());
        let windows = Windows::new(display, &touch);
        let handle = windows.clone();
        let voice = VoiceTiles::new(&touch);
        let media = MediaCard::new(&touch);
        let home = HomeZone::new(touch.clone());
        let pages = Pages::new(touch, move || handle.set_hidden(true));

        let left = side_zone();
        let right = side_zone();
        media.widget().set_vexpand(true);
        media.widget().set_valign(gtk::Align::End);
        left.append(voice.widget());
        left.append(media.widget());
        right.append(home.widget());
        let zones = gtk::Box::builder()
            .css_classes(["zones"])
            .spacing(MARGIN)
            .build();
        zones.append(&left);
        pages.widget().set_hexpand(true);
        zones.append(pages.widget());
        zones.append(&right);
        windows.set_content(&zones);
        Self {
            backend,
            watchdog: RefCell::new(Watchdog::new()),
            windows,
            pages,
            voice,
            media,
            home,
            status: StatusAction::default(),
        }
    }

    /// If the backend hangs, both integrations look as if they were not
    /// connected, and a tap does nothing. The backend watches this thread in
    /// return. The beat must not depend on frames: without a screen or behind a
    /// busy compositor there are none.
    fn check_backend(&self) {
        self.backend.interface_beats();
        let verdict = self.watchdog.borrow_mut().check(self.backend.silence());
        match verdict {
            Some(Verdict::Lost) => {
                tracing::error!("{}", fl!("backend-silent"));
                self.voice.show(DiscordState::unknown(Link::Offline));
                self.home.show_link(Link::Offline);
                self.status.lost();
            }
            Some(Verdict::Back) => self.backend.refresh(),
            Some(Verdict::Final) => pulse::give_up(&fl!("backend-given-up")),
            None => {}
        }
    }

    fn handle(&self, event: Event) {
        if !self.watchdog.borrow_mut().admits(&event) {
            return;
        }
        self.status.follow(&event);
        match event {
            Event::Config(config) => self.configure(config),
            Event::ActionFailed {
                revision,
                page,
                key,
            } => self.pages.show_failure(revision, page, key),
            Event::Discord(state) => self.voice.show(state),
            Event::HassLink(link) => self.home.show_link(link),
            Event::Entity(state) => self.home.show(&state),
            // On the deck they all look the same.
            Event::HassNoLogin(_) | Event::Anew(_) => {}
            Event::Media(state) => self.media.show(state.as_ref()),
            Event::Volume(output) => self.media.show_volume(output),
        }
    }

    /// Without a valid configuration the current pages stay, at the start the
    /// default ones.
    fn configure(&self, config: Result<Config, ConfigError>) {
        match config {
            Ok(config) => {
                self.backend.configure(&config);
                self.home.configure(config.home);
                self.pages.set_pages(config.pages);
                self.pages.set_error(None);
            }
            Err(error) => {
                tracing::warn!("{}", fl!("config-invalid-log", error = error.to_string()));
                if self.pages.is_empty() {
                    let default =
                        config::parse(config::default_text(language())).expect("valid default");
                    self.pages.set_pages(default.pages);
                }
                self.pages.set_error(Some(&error));
            }
        }
    }
}

fn side_zone() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(GAP)
        .width_request(SIDE)
        .css_classes(["side"])
        .build()
}

/// A symbol drawn for the deck. It takes the colour of the text.
pub(crate) fn svg(data: &'static [u8]) -> gtk::Svg {
    gtk::Svg::from_bytes(&glib::Bytes::from_static(data))
}

pub(crate) fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, set: bool) {
    if set {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
