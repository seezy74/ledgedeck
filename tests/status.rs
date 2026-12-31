//! What the deck says on the bus and what the settings window understands, on a
//! bus of their own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gio, glib};
use ledgedeck::discord::{DiscordState, Voice};
use ledgedeck::settings::connections::deck::{Deck, Watch};
use ledgedeck::state::{Event, Link, NoLogin};
use ledgedeck::ui::status::{STATUS, Status, StatusAction};
use ledgedeck::ui::{APP_ID, object_path};
use tempfile::TempDir;

/// Without any services that it could start.
struct Bus {
    directory: TempDir,
    daemon: Child,
}

impl Bus {
    fn start() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("bus.conf");
        let text = format!(
            "<busconfig><listen>unix:path={}</listen><policy context=\"default\">\
             <allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/>\
             </policy></busconfig>",
            directory.path().join("bus").display()
        );
        fs::write(&config, text).unwrap();
        let daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .arg("--nofork")
            .spawn()
            .unwrap();
        let bus = Self { directory, daemon };
        let end = Instant::now() + Duration::from_secs(10);
        while !bus.socket().exists() {
            assert!(Instant::now() < end, "no bus");
            std::thread::sleep(Duration::from_millis(5));
        }
        bus
    }

    fn socket(&self) -> PathBuf {
        self.directory.path().join("bus")
    }

    fn connect(&self) -> gio::DBusConnection {
        let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
        let address = format!("unix:path={}", self.socket().display());
        gio::DBusConnection::for_address_sync(&address, flags, None, gio::Cancellable::NONE)
            .unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// A deck as far as others on the bus see it.
struct Running {
    bus: gio::DBusConnection,
    status: StatusAction,
}

impl Running {
    fn start(bus: &Bus, says_status: bool) -> Self {
        let bus = bus.connect();
        let actions = gio::SimpleActionGroup::new();
        actions.add_action(&gio::SimpleAction::new("toggle", None));
        let status = StatusAction::default();
        if says_status {
            actions.add_action(status.action());
        }
        bus.export_action_group(&object_path(), &actions).unwrap();
        let reply = bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            Some(&(APP_ID, 0u32).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        );
        assert_eq!(reply.unwrap().get(), Some((1u32,)));
        Self { bus, status }
    }

    fn stop(self) {
        self.bus.close_sync(gio::Cancellable::NONE).unwrap();
    }
}

struct Window {
    watch: Watch,
    seen: Rc<RefCell<Vec<Deck>>>,
}

impl Window {
    fn open(bus: &Bus) -> Self {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let watch = Watch::new(&bus.connect(), move |deck| log.borrow_mut().push(deck));
        assert_eq!(watch.now(), Deck::Asking);
        Self { watch, seen }
    }

    async fn sees(&self, deck: Deck) {
        let end = Instant::now() + Duration::from_secs(10);
        while self.watch.now() != deck {
            assert!(Instant::now() < end, "{deck:?}: {:?}", self.seen);
            glib::timeout_future(Duration::from_millis(2)).await;
        }
        assert_eq!(self.seen.borrow().last(), Some(&deck));
    }
}

fn run(test: impl Future<Output = ()>) {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| context.block_on(test))
        .unwrap();
}

fn running(discord: Link, home_assistant: Link) -> Deck {
    Deck::Running(Status {
        discord,
        home_assistant,
        no_login: None,
    })
}

fn discord(link: Link) -> Event {
    let voice = (link == Link::Online).then_some(Voice {
        mute: true,
        deaf: false,
    });
    Event::Discord(DiscordState {
        voice,
        ..DiscordState::unknown(link)
    })
}

#[test]
fn the_window_follows_the_links_of_the_deck() {
    run(async {
        let bus = Bus::start();
        let window = Window::open(&bus);
        window.sees(Deck::Stopped).await;
        let deck = Running::start(&bus, true);
        window.sees(running(Link::Offline, Link::Offline)).await;
        for link in [Link::Connecting, Link::NeedsLogin, Link::Online] {
            deck.status.follow(&discord(link));
            window.sees(running(link, Link::Offline)).await;
        }
        for link in [Link::Connecting, Link::NeedsLogin, Link::Online] {
            deck.status.follow(&Event::HassLink(link));
            window.sees(running(Link::Online, link)).await;
        }
        // Why it needs a login, until something else is the case.
        let other_address = |discord| {
            Deck::Running(Status {
                discord,
                home_assistant: Link::NeedsLogin,
                no_login: Some(NoLogin::OtherAddress),
            })
        };
        deck.status.follow(&Event::HassLink(Link::NeedsLogin));
        deck.status
            .follow(&Event::HassNoLogin(NoLogin::OtherAddress));
        window.sees(other_address(Link::Online)).await;
        deck.status.follow(&discord(Link::Connecting));
        window.sees(other_address(Link::Connecting)).await;
        deck.status.follow(&discord(Link::Online));
        deck.status.follow(&Event::HassLink(Link::Online));
        window.sees(running(Link::Online, Link::Online)).await;
        // Another window that opens now gets the same answer.
        let second = Window::open(&bus);
        second.sees(running(Link::Online, Link::Online)).await;
        // The watchdog of the deck.
        deck.status.lost();
        window.sees(running(Link::Offline, Link::Offline)).await;

        deck.stop();
        window.sees(Deck::Stopped).await;
        let deck = Running::start(&bus, true);
        deck.status.follow(&discord(Link::Connecting));
        window.sees(running(Link::Connecting, Link::Offline)).await;
    });
}

#[test]
fn an_older_deck_is_not_taken_for_an_unconnected_one() {
    run(async {
        let bus = Bus::start();
        let deck = Running::start(&bus, false);
        let window = Window::open(&bus);
        window.sees(Deck::Silent).await;
        deck.stop();
        window.sees(Deck::Stopped).await;
        let _new = Running::start(&bus, true);
        window.sees(running(Link::Offline, Link::Offline)).await;
    });
}

/// Nobody can make the deck say something else, and it reacts to nothing.
#[test]
fn the_status_can_only_be_read() {
    run(async {
        let bus = Bus::start();
        let deck = Running::start(&bus, true);
        deck.status.follow(&discord(Link::Online));
        let other = bus.connect();
        // One that the deck could have as well, and something else.
        let entries = [("discord", "needs-login"), ("home-assistant", "online")];
        for state in [HashMap::from(entries).to_variant(), "x".to_variant()] {
            let parameters = glib::Variant::tuple_from_iter([
                STATUS.to_variant(),
                glib::Variant::from_variant(&state),
                glib::VariantDict::new(None).end(),
            ]);
            let answer = other.call_future(
                Some(APP_ID),
                &object_path(),
                "org.gtk.Actions",
                "SetState",
                Some(&parameters),
                None,
                gio::DBusCallFlags::NONE,
                2000,
            );
            let _ = answer.await;
        }
        let window = Window::open(&bus);
        window.sees(running(Link::Online, Link::Offline)).await;
        assert!(!deck.status.action().is_enabled());
    });
}
