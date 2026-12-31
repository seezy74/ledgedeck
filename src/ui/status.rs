//! What the deck tells others on the bus: how its links stand. An action with a
//! state and nothing to activate, because GApplication exports it already.

use std::cell::Cell;
use std::collections::HashMap;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::state::{Event, Link, NoLogin};

/// Its state is a dictionary from [`DISCORD`] and [`HOME_ASSISTANT`] to the name
/// of a link. [`REASON`] is only there if it says more than the link.
pub const STATUS: &str = "status";
const DISCORD: &str = "discord";
const HOME_ASSISTANT: &str = "home-assistant";
const REASON: &str = "home-assistant-reason";

const LINKS: [(Link, &str); 4] = [
    (Link::Offline, "offline"),
    (Link::Connecting, "connecting"),
    (Link::Online, "online"),
    (Link::NeedsLogin, "needs-login"),
];
const REASONS: [(NoLogin, &str); 2] = [
    (NoLogin::Missing, "missing"),
    (NoLogin::OtherAddress, "other-address"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub discord: Link,
    pub home_assistant: Link,
    /// Why Home Assistant needs a login, unless it has rejected the one there is.
    pub no_login: Option<NoLogin>,
}

impl Status {
    /// While nothing is known, as on the deck.
    const UNKNOWN: Self = Self {
        discord: Link::Offline,
        home_assistant: Link::Offline,
        no_login: None,
    };

    fn to_variant(self) -> glib::Variant {
        let name = |link| LINKS.iter().find(|(other, _)| *other == link);
        let name = |link| name(link).map_or("", |(_, name)| name);
        let mut names = HashMap::from([
            (DISCORD, name(self.discord)),
            (HOME_ASSISTANT, name(self.home_assistant)),
        ]);
        let reason = REASONS
            .iter()
            .find(|(reason, _)| Some(*reason) == self.no_login);
        names.extend(reason.map(|(_, name)| (REASON, *name)));
        names.to_variant()
    }

    /// `None` if it is from a deck that says something else.
    pub fn from_variant(variant: &glib::Variant) -> Option<Self> {
        let names: HashMap<String, String> = variant.get()?;
        let link = |key: &str| {
            let name = names.get(key)?;
            let known = LINKS.iter().find(|(_, other)| other == name);
            known.map(|(link, _)| *link)
        };
        Some(Self {
            discord: link(DISCORD)?,
            home_assistant: link(HOME_ASSISTANT)?,
            no_login: names.get(REASON).and_then(|name| {
                let known = REASONS.iter().find(|(_, other)| other == name);
                known.map(|(reason, _)| *reason)
            }),
        })
    }
}

/// The action and what it says at the moment.
pub struct StatusAction {
    action: gio::SimpleAction,
    now: Cell<Status>,
}

impl Default for StatusAction {
    fn default() -> Self {
        let now = Status::UNKNOWN;
        let action = gio::SimpleAction::new_stateful(STATUS, None, &now.to_variant());
        action.set_enabled(false);
        // Otherwise anybody on the bus could set it.
        action.connect_change_state(|_, _| {});
        Self {
            action,
            now: Cell::new(now),
        }
    }
}

impl StatusAction {
    pub fn action(&self) -> &gio::SimpleAction {
        &self.action
    }

    /// For everything that the deck shows.
    pub fn follow(&self, event: &Event) {
        let now = self.now.get();
        match event {
            Event::Discord(state) => self.show(Status {
                discord: state.link,
                ..now
            }),
            Event::HassLink(link) => self.show(Status {
                home_assistant: *link,
                no_login: None,
                ..now
            }),
            Event::HassNoLogin(reason) => self.show(Status {
                no_login: Some(*reason),
                ..now
            }),
            _ => {}
        }
    }

    /// Nothing that has been reported counts any more.
    pub fn lost(&self) {
        self.show(Status::UNKNOWN);
    }

    fn show(&self, status: Status) {
        // Others hear about it only if it is another state.
        if self.now.replace(status) != status {
            self.action.set_state(&status.to_variant());
        }
    }
}
