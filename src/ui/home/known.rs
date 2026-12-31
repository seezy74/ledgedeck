//! What the zone knows: the latest configuration and the latest news from the
//! integration. The two come on different ways and in any order.

use std::collections::HashMap;

use crate::config::Home;
use crate::hass::{EntityState, Kind};
use crate::state::Link;

pub struct Known {
    /// `None` before the first valid configuration.
    home: Option<Option<Home>>,
    /// Only ever what the integration has said. It reports nothing twice, so
    /// neither this nor the states may be given up for a new configuration.
    link: Link,
    states: HashMap<(Kind, String), EntityState>,
    /// The latest names from Home Assistant. Unlike the states they stay when
    /// the link is lost.
    names: HashMap<(Kind, String), String>,
}

impl Known {
    pub fn new() -> Self {
        Self {
            home: None,
            // The integration begins with an attempt.
            link: Link::Connecting,
            states: HashMap::new(),
            names: HashMap::new(),
        }
    }

    /// Returns whether anything is different now.
    pub fn configure(&mut self, home: Option<Home>) -> bool {
        let new = Some(home);
        let changed = self.home != new;
        self.home = new;
        changed
    }

    pub fn report_link(&mut self, link: Link) {
        self.link = link;
        if link != Link::Online {
            self.states.clear();
        }
    }

    pub fn report(&mut self, state: &EntityState) {
        let (kind, id, name) = identity(state);
        let key = (kind, id.to_owned());
        // An entity that has disappeared has only its ID for a name.
        if name != id {
            self.names.insert(key.clone(), name.to_owned());
        }
        self.states.insert(key, state.clone());
    }

    pub fn home(&self) -> Option<&Option<Home>> {
        self.home.as_ref()
    }

    pub fn link(&self) -> Link {
        self.link
    }

    /// `None` as long as nothing is known about the entity.
    pub fn state(&self, kind: Kind, id: &str) -> Option<&EntityState> {
        // Until then the integration is still going through them.
        if self.link != Link::Online {
            return None;
        }
        self.states.get(&(kind, id.to_owned()))
    }

    /// The user's own name first, then the latest one from Home Assistant.
    pub fn name<'a>(&'a self, kind: Kind, id: &'a str) -> &'a str {
        let own = self
            .home
            .iter()
            .flatten()
            .find_map(|home| home.names.get(id));
        own.or_else(|| self.names.get(&(kind, id.to_owned())))
            .map_or(id, String::as_str)
    }
}

pub fn identity(state: &EntityState) -> (Kind, &str, &str) {
    match state {
        EntityState::Climate { id, name, .. } => (Kind::Climate, id, name),
        EntityState::Light { id, name, .. } => (Kind::Light, id, name),
        EntityState::Sensor { id, name, .. } => (Kind::Sensor, id, name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "http://old";
    const NEW: &str = "http://new";

    fn home(url: &str, lights: &[&str]) -> Home {
        Home {
            url: Some(url.to_owned()),
            entities: lights.iter().map(|id| id.to_string()).collect(),
            names: HashMap::new(),
        }
    }

    fn light(id: &str, name: &str, brightness: u8) -> EntityState {
        EntityState::Light {
            id: id.into(),
            name: name.into(),
            on: Some(true),
            brightness: Some(brightness),
            dimmable: true,
        }
    }

    /// Everything a connection brings, in the order of the integration.
    fn connect(known: &mut Known, states: &[EntityState]) {
        known.report_link(Link::Connecting);
        for state in states {
            known.report(state);
        }
        known.report_link(Link::Online);
    }

    /// Connected to the old address with one light.
    fn connected() -> Known {
        let mut known = Known::new();
        assert!(known.configure(Some(home(OLD, &["light.a"]))));
        connect(&mut known, &[light("light.a", "Decke 1", 10)]);
        known
    }

    fn state(known: &Known, id: &str) -> Option<EntityState> {
        known.state(Kind::Light, id).cloned()
    }

    #[test]
    fn states_count_only_while_online() {
        let mut known = Known::new();
        known.configure(Some(home(OLD, &["light.a"])));
        assert_eq!(state(&known, "light.a"), None);
        let a = light("light.a", "Decke 1", 10);
        known.report_link(Link::Connecting);
        known.report(&a);
        assert_eq!(state(&known, "light.a"), None, "not all are there yet");
        known.report_link(Link::Online);
        assert_eq!(state(&known, "light.a"), Some(a));
        let b = light("light.a", "Decke 1", 20);
        known.report(&b);
        assert_eq!(state(&known, "light.a"), Some(b));
        for link in [Link::Offline, Link::Connecting, Link::NeedsLogin] {
            let mut known = connected();
            known.report_link(link);
            assert_eq!(state(&known, "light.a"), None);
            // They do not come back with the link.
            known.report_link(Link::Online);
            assert_eq!(state(&known, "light.a"), None);
        }
    }

    /// `ledgedeck setup home-assistant` tells the integration at once, but the
    /// zone hears of it only when the file has been read again. By then all has
    /// been reported, and nothing is reported twice.
    #[test]
    fn the_news_may_come_before_the_new_address() {
        let new = light("light.a", "Decke 1", 99);
        let mut known = connected();
        known.report_link(Link::Offline);
        connect(&mut known, std::slice::from_ref(&new));
        assert!(known.configure(Some(home(NEW, &["light.a"]))));
        assert_eq!(known.link(), Link::Online);
        assert_eq!(state(&known, "light.a"), Some(new));
    }

    #[test]
    fn the_news_may_come_after_the_new_address() {
        let new = light("light.a", "Decke 1", 99);
        let mut known = connected();
        assert!(known.configure(Some(home(NEW, &["light.a"]))));
        // The integration ends the old connection and says so.
        known.report_link(Link::Offline);
        assert_eq!(state(&known, "light.a"), None);
        connect(&mut known, std::slice::from_ref(&new));
        assert_eq!(state(&known, "light.a"), Some(new));
    }

    /// Between any two pieces of news, and also before the first.
    #[test]
    fn at_the_end_it_does_not_matter_when_the_configuration_has_come() {
        let new = light("light.a", "Decke 1", 99);
        let news: [&dyn Fn(&mut Known); 4] = [
            &|known| known.report_link(Link::Offline),
            &|known| known.report_link(Link::Connecting),
            &|known| known.report(&new),
            &|known| known.report_link(Link::Online),
        ];
        for position in 0..=news.len() {
            let mut known = connected();
            for (index, piece) in news.iter().enumerate() {
                if index == position {
                    known.configure(Some(home(NEW, &["light.a"])));
                }
                piece(&mut known);
            }
            known.configure(Some(home(NEW, &["light.a"])));
            assert_eq!(known.link(), Link::Online, "{position}");
            assert_eq!(state(&known, "light.a"), Some(new.clone()), "{position}");
        }
    }

    #[test]
    fn a_configuration_never_changes_the_link() {
        for link in [
            Link::Offline,
            Link::Connecting,
            Link::Online,
            Link::NeedsLogin,
        ] {
            let mut known = Known::new();
            known.report_link(link);
            for home in [Some(home(OLD, &["light.a"])), Some(home(NEW, &[])), None] {
                assert!(known.configure(home));
                assert_eq!(known.link(), link);
            }
        }
    }

    #[test]
    fn a_device_that_is_new_in_the_list_is_unknown_until_it_is_reported() {
        let mut known = connected();
        assert!(known.configure(Some(home(OLD, &["light.b", "light.a"]))));
        assert_eq!(state(&known, "light.b"), None);
        assert_eq!(known.name(Kind::Light, "light.b"), "light.b");
        assert!(state(&known, "light.a").is_some());
        let b = light("light.b", "Decke 2", 30);
        known.report(&b);
        assert_eq!(state(&known, "light.b"), Some(b));
        // The same ID as another kind of device is another entity.
        assert_eq!(known.state(Kind::Sensor, "light.b"), None);
    }

    #[test]
    fn new_names_keep_the_values() {
        let mut known = connected();
        let before = state(&known, "light.a");
        let mut named = home(OLD, &["light.a"]);
        named.names.insert("light.a".into(), "Esstisch".into());
        assert!(known.configure(Some(named.clone())));
        assert_eq!(known.name(Kind::Light, "light.a"), "Esstisch");
        assert_eq!(known.link(), Link::Online);
        assert_eq!(state(&known, "light.a"), before);
        assert!(before.is_some());
        assert!(!known.configure(Some(named)), "nothing is different");
        // Without it Home Assistant's name is back.
        assert!(known.configure(Some(home(OLD, &["light.a"]))));
        assert_eq!(known.name(Kind::Light, "light.a"), "Decke 1");
    }

    #[test]
    fn a_new_order_keeps_the_values() {
        let mut known = Known::new();
        known.configure(Some(home(OLD, &["light.a", "light.b"])));
        let (a, b) = (light("light.a", "A", 10), light("light.b", "B", 20));
        connect(&mut known, &[a.clone(), b.clone()]);
        // The zone is built anew, and the integration says nothing about it.
        assert!(known.configure(Some(home(OLD, &["light.b", "light.a"]))));
        assert_eq!(state(&known, "light.a"), Some(a));
        assert_eq!(state(&known, "light.b"), Some(b));
    }

    #[test]
    fn names_stay_when_the_link_or_the_device_is_lost() {
        let mut known = connected();
        // A device that has disappeared has only its ID for a name.
        known.report(&light("light.a", "light.a", 10));
        assert_eq!(known.name(Kind::Light, "light.a"), "Decke 1");
        known.report_link(Link::Offline);
        assert_eq!(known.name(Kind::Light, "light.a"), "Decke 1");

        let mut named = home(OLD, &["light.a"]);
        named.names.insert("light.a".into(), "Esstisch".into());
        let mut known = Known::new();
        known.configure(Some(named));
        for link in [Link::Offline, Link::NeedsLogin, Link::Online] {
            known.report_link(link);
            assert_eq!(known.name(Kind::Light, "light.a"), "Esstisch");
        }
        known.report(&light("light.a", "Decke 1", 10));
        assert_eq!(known.name(Kind::Light, "light.a"), "Esstisch");
    }

    #[test]
    fn the_first_configuration_always_counts() {
        let mut known = Known::new();
        assert!(known.home().is_none());
        assert!(known.configure(None));
        assert_eq!(known.home(), Some(&None));
        assert!(!known.configure(None));
    }
}
