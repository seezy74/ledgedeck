//! What the running deck says about its links. Only listens: it neither starts
//! the deck nor activates anything.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::fl;
use crate::ui::status::{STATUS, Status};
use crate::ui::{APP_ID, object_path};

const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const ACTIONS: &str = "org.gtk.Actions";
/// A deck that hangs does not answer.
const LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deck {
    /// It has not been asked yet, or has not answered yet.
    Asking,
    Stopped,
    /// It is running, but does not say how it stands, for example because it hangs.
    Silent,
    Running(Status),
}

/// Reports every change until it is dropped.
pub struct Watch(Rc<Inner>);

struct Inner {
    now: Cell<Deck>,
    changed: Box<dyn Fn(Deck)>,
    /// Of the deck that is running now.
    signals: RefCell<Option<gio::SignalSubscription>>,
    /// Whether another deck starts or this one ends. `bus_watch_name` would do
    /// the same, but its binding panics when the bus goes away.
    owners: RefCell<Option<gio::SignalSubscription>>,
}

impl Watch {
    pub fn new(bus: &gio::DBusConnection, changed: impl Fn(Deck) + 'static) -> Self {
        let inner = Rc::new(Inner {
            now: Cell::new(Deck::Asking),
            changed: Box::new(changed),
            signals: RefCell::default(),
            owners: RefCell::default(),
        });
        let this = Rc::downgrade(&inner);
        let owners = bus.subscribe_to_signal(
            Some(DBUS),
            Some(DBUS),
            Some("NameOwnerChanged"),
            Some(DBUS_PATH),
            Some(APP_ID),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let Some((_, _, owner)) = signal.parameters.get::<(String, String, String)>() {
                    Inner::show_owner(&this, signal.connection, &owner);
                }
            },
        );
        inner.owners.replace(Some(owners));

        let answer = bus.call_future(
            Some(DBUS),
            DBUS_PATH,
            DBUS,
            "GetNameOwner",
            Some(&(APP_ID,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            LIMIT.as_millis() as i32,
        );
        let (this, bus) = (Rc::downgrade(&inner), bus.clone());
        glib::spawn_future_local(async move {
            // An error means that there is none.
            let owner = answer.await.ok().and_then(|answer| answer.get());
            let (owner,) = owner.unwrap_or((String::new(),));
            let is_known = |inner: Rc<Inner>| {
                inner.now.get() != Deck::Asking || inner.signals.borrow().is_some()
            };
            // A signal may have been faster.
            if !this.upgrade().is_none_or(is_known) {
                Inner::show_owner(&this, &bus, &owner);
            }
        });
        Self(inner)
    }

    pub fn now(&self) -> Deck {
        self.0.now.get()
    }
}

impl Inner {
    fn show(&self, deck: Deck) {
        if self.now.replace(deck) != deck {
            (self.changed)(deck);
        }
    }

    /// Without an owner of the name there is no deck.
    fn show_owner(this: &Weak<Self>, bus: &gio::DBusConnection, owner: &str) {
        if !owner.is_empty() {
            Self::ask(this, bus, owner);
        } else if let Some(inner) = this.upgrade() {
            inner.signals.take();
            inner.show(Deck::Stopped);
        }
    }

    /// `owner` is the deck that has just started, so whatever an earlier one still
    /// has to say does not count.
    fn ask(this: &Weak<Self>, bus: &gio::DBusConnection, owner: &str) {
        let Some(inner) = this.upgrade() else {
            return;
        };
        let changed = this.clone();
        // Before asking, so that no change is missed in between.
        let signals = bus.subscribe_to_signal(
            Some(owner),
            Some(ACTIONS),
            Some("Changed"),
            Some(&object_path()),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let Some(inner) = changed.upgrade()
                    && let Some(deck) = change(signal.parameters)
                {
                    inner.show(deck);
                }
            },
        );
        inner.signals.replace(Some(signals));
        inner.show(Deck::Asking);

        let answer = bus.call_future(
            Some(owner),
            &object_path(),
            ACTIONS,
            "DescribeAll",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            LIMIT.as_millis() as i32,
        );
        let this = this.clone();
        let owner = owner.to_owned();
        glib::spawn_future_local(async move {
            let answer = answer.await;
            let Some(inner) = this.upgrade() else {
                return;
            };
            if let Err(error) = &answer {
                let error = error.to_string();
                tracing::info!(
                    "{}",
                    fl!("deck-tells-nothing", owner = owner, error = error)
                );
            }
            // A signal has brought it already, or that deck is gone.
            if inner.now.get() == Deck::Asking {
                let state = answer.ok().and_then(|answer| {
                    let actions = answer.try_child_value(0)?;
                    status(&lookup(&actions, STATUS)?)
                });
                inner.show(state.unwrap_or(Deck::Silent));
            }
        });
    }
}

/// What a signal says about the action: `(removed, enabled, states, added)`.
fn change(parameters: &glib::Variant) -> Option<Deck> {
    let added = parameters.try_child_value(3)?;
    if let Some(description) = lookup(&added, STATUS) {
        return Some(status(&description).unwrap_or(Deck::Silent));
    }
    let states = parameters.try_child_value(2)?;
    let state = lookup(&states, STATUS)?;
    Some(running(&state))
}

/// What the description of the action says: `(enabled, parameter type, state)`,
/// the last one in a list.
fn status(description: &glib::Variant) -> Option<Deck> {
    let state = description.try_child_value(2)?.try_child_value(0)?;
    Some(running(&state.as_variant()?))
}

fn running(state: &glib::Variant) -> Deck {
    Status::from_variant(state).map_or(Deck::Silent, Deck::Running)
}

/// The value for this key in a dictionary, without the variant around it.
fn lookup(dictionary: &glib::Variant, key: &str) -> Option<glib::Variant> {
    let entry = dictionary.iter().find(|entry| {
        let name = entry.try_child_value(0);
        name.is_some_and(|name| name.str() == Some(key))
    })?;
    let value = entry.try_child_value(1)?;
    if value.type_() == glib::VariantTy::VARIANT {
        return value.as_variant();
    }
    Some(value)
}
