//! What Home Assistant has, prepared for searching and for the rows. Knows
//! neither GTK nor how the list has come here.

use std::collections::{HashMap, HashSet};

use crate::config::Home;
use crate::fl;
use crate::hass::Kind;
use crate::hass::list::{List, Listed};
use crate::settings::search::{Fit, fit, fold};

/// Why a device cannot be chosen, although Home Assistant knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Hidden,
    Inactive,
}

impl Presence {
    fn describe(self, device: &Listed) -> Description {
        let room = room_of(device);
        Description {
            name: device.name.clone(),
            detail: match self {
                Self::Hidden => fl!("device-hidden", area = room),
                Self::Inactive => fl!("device-inactive", area = room),
            },
            is_missing: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Room {
    #[default]
    All,
    /// Devices that are in none.
    None,
    Named(String),
}

impl Room {
    pub fn label(&self) -> String {
        match self {
            Self::All => fl!("device-all-areas"),
            Self::None => fl!("device-no-area"),
            Self::Named(room) => room.clone(),
        }
    }
}

/// Which of the available devices are shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// `None` for all kinds.
    pub kind: Option<Kind>,
    pub room: Room,
}

/// What the row of a device says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    /// The name from Home Assistant, or the ID as long as that is unknown.
    pub name: String,
    /// The room and whatever else there is to say.
    pub detail: String,
    /// Home Assistant does not know it.
    pub is_missing: bool,
}

/// An available device.
#[derive(Debug)]
pub struct Device {
    pub listed: Listed,
    pub detail: String,
    folded_name: String,
    /// Name, ID and room. "Feuchte" is said as often as "Feuchtigkeit", but it
    /// is no part of that word.
    folded: String,
}

#[derive(Debug)]
pub struct Devices {
    /// In the order of [`List`].
    pub available: Vec<Device>,
    pub rooms: Vec<String>,
    /// Whether Home Assistant has told everything about rooms and hidden devices.
    pub is_complete: bool,
    known: HashMap<String, Description>,
}

impl Devices {
    pub fn new(list: List) -> Self {
        let mut same: HashMap<(&str, Option<&str>), usize> = HashMap::new();
        for device in &list.available {
            *same
                .entry((&device.name, device.area.as_deref()))
                .or_default() += 1;
        }
        let is_ambiguous =
            |device: &Listed| same[&(device.name.as_str(), device.area.as_deref())] > 1;
        let available: Vec<Device> = list
            .available
            .iter()
            .map(|device| {
                let area = device.area.as_deref().unwrap_or_default();
                let mut folded = fold(&format!("{}\n{}\n{area}", device.name, device.id));
                if folded.contains("feuchtigkeit") {
                    folded.push_str("\nfeuchte");
                }
                Device {
                    listed: device.clone(),
                    detail: detail(device, is_ambiguous(device)),
                    folded_name: fold(&device.name),
                    folded,
                }
            })
            .collect();
        let areas = list
            .available
            .iter()
            .filter_map(|device| device.area.clone());
        let mut rooms: Vec<String> = areas.collect::<HashSet<_>>().into_iter().collect();
        rooms.sort_by_cached_key(|room| (fold(room), room.clone()));

        let mut known = HashMap::new();
        let others = [
            (Presence::Hidden, &list.hidden),
            (Presence::Inactive, &list.inactive),
        ];
        for (presence, devices) in others {
            for device in devices {
                known.insert(device.id.clone(), presence.describe(device));
            }
        }
        for Device { listed, detail, .. } in &available {
            let description = Description {
                name: listed.name.clone(),
                detail: detail.clone(),
                is_missing: false,
            };
            known.insert(listed.id.clone(), description);
        }
        Self {
            available,
            rooms,
            is_complete: list.is_complete,
            known,
        }
    }

    /// What the choice of rooms offers, in this order.
    pub fn room_choices(&self) -> Vec<Room> {
        let named = self.rooms.iter().cloned().map(Room::Named);
        let mut choices = vec![Room::All];
        choices.extend(named);
        choices.push(Room::None);
        choices
    }

    /// Where this room is among the choices of this list, which may be a newer
    /// one than that in which the user has chosen it. All rooms if it is gone.
    pub fn position_of_room(&self, room: &Room) -> usize {
        let choices = self.room_choices();
        choices.iter().position(|other| other == room).unwrap_or(0)
    }

    /// Where this device is among those `found`, else the first one.
    pub fn position_of(&self, found: &[usize], id: Option<&str>) -> usize {
        let is_it = |index: &usize| Some(self.available[*index].listed.id.as_str()) == id;
        found.iter().position(is_it).unwrap_or(0)
    }

    /// The numbers of the devices that fit, the best first.
    pub fn search(
        &self,
        query: &str,
        filter: &Filter,
        names: &HashMap<String, String>,
    ) -> Vec<usize> {
        let query = fold(query);
        let mut found: Vec<(Fit, usize)> = Vec::new();
        for (index, device) in self.available.iter().enumerate() {
            let Listed { id, area, kind, .. } = &device.listed;
            let is_in_room = match &filter.room {
                Room::All => true,
                Room::None => area.is_none(),
                Room::Named(room) => area.as_ref() == Some(room),
            };
            if !is_in_room || filter.kind.is_some_and(|other| other != *kind) {
                continue;
            }
            let own = names.get(id).map(|name| fold(name));
            let name = own.as_deref().unwrap_or(&device.folded_name);
            if let Some(fit) = fit(&query, name, &device.folded) {
                found.push((fit, index));
            }
        }
        found.sort_unstable();
        found.into_iter().map(|(_, index)| index).collect()
    }
}

/// For a device on the deck. `devices` is `None` as long as Home Assistant has
/// not told anything.
pub fn describe(devices: Option<&Devices>, home: &Home, id: &str) -> Description {
    let only_id = || Description {
        name: id.to_owned(),
        detail: String::new(),
        is_missing: false,
    };
    let Some(devices) = devices else {
        let kind = Kind::of(id).map_or(String::new(), kind_name);
        // Without a name the ID is there already.
        let detail = if home.names.contains_key(id) {
            id.to_owned()
        } else {
            kind
        };
        return Description {
            detail,
            ..only_id()
        };
    };
    devices
        .known
        .get(id)
        .cloned()
        .unwrap_or_else(|| Description {
            detail: fl!("device-missing"),
            is_missing: true,
            ..only_id()
        })
}

/// The room, and the ID if there is no other way to tell it from the others.
fn detail(device: &Listed, is_ambiguous: bool) -> String {
    match &device.area {
        Some(area) if !is_ambiguous => area.clone(),
        _ => format!("{} · {}", room_of(device), device.id),
    }
}

fn room_of(device: &Listed) -> String {
    let area = device.area.clone();
    area.unwrap_or_else(|| fl!("device-no-area"))
}

pub fn kind_name(kind: Kind) -> String {
    match kind {
        Kind::Light => fl!("kind-light"),
        Kind::Climate => fl!("kind-climate"),
        Kind::Sensor => fl!("kind-sensor"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn listed(id: &str, name: &str, area: &str) -> Listed {
        Listed {
            id: id.into(),
            name: name.into(),
            area: (!area.is_empty()).then(|| area.into()),
            kind: Kind::of(id).unwrap(),
        }
    }

    fn devices() -> Devices {
        Devices::new(List {
            available: vec![
                listed("light.kueche", "Decke", "Küche"),
                listed("light.wohnen", "Decke", "Wohnzimmer"),
                listed("climate.bad", "Heizung", "Bad"),
                listed("sensor.bad_temp", "Sensor Temperatur", "Bad"),
                listed("sensor.wohnen_hum", "Sensor Luftfeuchtigkeit", "Wohnzimmer"),
                listed("sensor.wohnen_temp", "Sensor Temperatur", "Wohnzimmer"),
                listed("sensor.wohnen_temp_2", "Sensor Temperatur", "Wohnzimmer"),
                listed("sensor.sun", "Nächster Sonnenaufgang", ""),
            ],
            hidden: vec![listed("light.hidden", "Versteckt", "Bad")],
            inactive: vec![listed("sensor.off", "Aus", "")],
            is_complete: true,
        })
    }

    fn found(query: &str, filter: &Filter, names: &[(&str, &str)]) -> Vec<String> {
        let names = names
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()));
        let devices = devices();
        let found = devices.search(query, filter, &names.collect());
        found
            .into_iter()
            .map(|index| devices.available[index].listed.id.clone())
            .collect()
    }

    fn search(query: &str) -> Vec<String> {
        found(query, &Filter::default(), &[])
    }

    #[test]
    fn all_words_are_looked_for_in_name_id_and_room() {
        assert_eq!(search("feuchte wohn"), ["sensor.wohnen_hum"]);
        assert_eq!(search("WOHNZIMMER decke"), ["light.wohnen"]);
        assert_eq!(search("küche"), search("kuche"));
        assert_eq!(search("kuche"), ["light.kueche"]);
        assert_eq!(search("nachster"), ["sensor.sun"]);
        assert_eq!(search("sensor.bad_temp"), ["sensor.bad_temp"]);
        assert_eq!(search("bad feuchte"), [""; 0]);
        assert_eq!(search(" ").len(), 8);
    }

    /// What is found depends on the names in Home Assistant and not on the language
    /// of the window.
    #[test]
    fn the_same_is_found_in_both_languages() {
        for query in [
            "feuchte wohn",
            "kuche",
            "NÄCHSTER",
            "decke",
            "light",
            "raum",
        ] {
            let english = search(query);
            let _german = speak(Language::De);
            assert_eq!(search(query), english, "{query}");
        }
    }

    #[test]
    fn rooms_and_kinds_are_called_so_in_both_languages() {
        for (language, rooms, kinds, details) in [
            (
                Language::En,
                ["All areas", "No area"],
                ["Light", "Climate", "Sensor"],
                [
                    "Bad · hidden in Home Assistant",
                    "Not found in Home Assistant",
                ],
            ),
            (
                Language::De,
                ["Alle Räume", "Kein Raum"],
                ["Licht", "Klima", "Sensor"],
                [
                    "Bad · in Home Assistant ausgeblendet",
                    "In Home Assistant nicht gefunden",
                ],
            ),
        ] {
            let _language = speak(language);
            assert_eq!([Room::All, Room::None].map(|room| room.label()), rooms);
            let all = [Kind::Light, Kind::Climate, Kind::Sensor];
            assert_eq!(all.map(kind_name), kinds);
            let devices = devices();
            let detail = |id| describe(Some(&devices), &Home::default(), id).detail;
            assert_eq!(["light.hidden", "light.gone"].map(detail), details);
        }
    }

    #[test]
    fn a_word_does_not_reach_from_one_field_into_the_next() {
        assert_eq!(search("deckelight"), [""; 0]);
        assert_eq!(search("wohnenwohnzimmer"), [""; 0]);
    }

    #[test]
    fn the_name_on_the_deck_is_found_as_well_as_the_other() {
        let names = [("sensor.wohnen_temp", "Wärme am Sofa")];
        let found = |query: &str| found(query, &Filter::default(), &names);
        assert_eq!(found("warme"), ["sensor.wohnen_temp"]);
        assert_eq!(found("sofa wohnzimmer"), ["sensor.wohnen_temp"]);
        assert_eq!(found("temperatur wohn").len(), 2);
    }

    #[test]
    fn names_that_begin_with_the_query_come_first() {
        assert_eq!(search("heiz"), ["climate.bad"]);
        // In the ID of the first one, in the name of the other.
        let ids = found("wohnen", &Filter::default(), &[("sensor.sun", "Wohnen")]);
        assert_eq!(ids[0], "sensor.sun");
        assert_eq!(ids.len(), 5);
    }

    #[test]
    fn kind_and_room_restrict_the_list() {
        let ids = |kind, room| found("", &Filter { kind, room }, &[]);
        let bad = || Room::Named("Bad".into());
        assert_eq!(ids(None, bad()), ["climate.bad", "sensor.bad_temp"]);
        assert_eq!(ids(Some(Kind::Climate), bad()), ["climate.bad"]);
        assert_eq!(ids(Some(Kind::Light), Room::All).len(), 2);
        assert_eq!(ids(Some(Kind::Light), Room::None), [""; 0]);
        assert_eq!(ids(None, Room::None), ["sensor.sun"]);
        let filter = Filter {
            kind: Some(Kind::Sensor),
            room: bad(),
        };
        assert_eq!(found("temperatur", &filter, &[]), ["sensor.bad_temp"]);
        assert_eq!(devices().rooms, ["Bad", "Küche", "Wohnzimmer"]);
    }

    /// Reloading may fail in between. What the user has chosen counts for the
    /// next list as well, wherever it is there.
    #[test]
    fn the_chosen_room_is_found_again_in_every_list() {
        let list = |rooms: &[&str]| {
            let available = rooms.iter().map(|room| listed("light.a", "A", room));
            Devices::new(List {
                available: available.collect(),
                ..List::default()
            })
        };
        let first = list(&["Bad", "Küche"]);
        let room = first.room_choices()[1].clone();
        assert_eq!(room, Room::Named("Bad".into()));
        assert_eq!(first.position_of_room(&room), 1);
        let second = list(&["Bad", "Arbeitszimmer", "Küche"]);
        assert_eq!(second.position_of_room(&room), 2);
        for (room, position) in [(Room::All, 0), (Room::None, 4)] {
            assert_eq!(second.position_of_room(&room), position);
            assert_eq!(second.room_choices()[position], room);
        }
        // Not "No area", which would be a filter that nobody has chosen.
        assert_eq!(list(&["Küche"]).position_of_room(&room), 0);
    }

    #[test]
    fn the_selected_device_is_found_again_in_every_list() {
        let devices = devices();
        let found = devices.search("wohn", &Filter::default(), &HashMap::new());
        let position = |id: Option<&str>| devices.position_of(&found, id);
        let id = |position: usize| devices.available[found[position]].listed.id.as_str();
        assert_eq!(
            id(position(Some("sensor.wohnen_temp"))),
            "sensor.wohnen_temp"
        );
        assert_ne!(position(Some("sensor.wohnen_temp")), 0);
        // It does not fit any more, or it is gone.
        for other in [None, Some("climate.bad"), Some("light.gone")] {
            assert_eq!(position(other), 0);
        }
        assert_eq!(devices.position_of(&[], Some("light.wohnen")), 0);
    }

    #[test]
    fn rooms_are_sorted_as_in_a_dictionary() {
        let available = ["Zimmer", "Bad", "Übergang", "Bad", "Terrasse", ""];
        let list = List {
            available: available.map(|room| listed("light.a", "A", room)).into(),
            ..List::default()
        };
        let rooms = Devices::new(list).rooms;
        assert_eq!(rooms, ["Bad", "Terrasse", "Übergang", "Zimmer"]);
    }

    #[test]
    fn the_id_is_shown_where_name_and_room_are_not_enough() {
        let _german = speak(Language::De);
        let devices = devices();
        let detail = |id: &str| {
            let device = devices.available.iter().find(|d| d.listed.id == id);
            device.unwrap().detail.as_str()
        };
        assert_eq!(detail("sensor.bad_temp"), "Bad");
        assert_eq!(
            detail("sensor.wohnen_temp"),
            "Wohnzimmer · sensor.wohnen_temp"
        );
        assert_eq!(detail("sensor.sun"), "Kein Raum · sensor.sun");
    }

    #[test]
    fn devices_on_the_deck_say_what_is_wrong_with_them() {
        let _german = speak(Language::De);
        let devices = devices();
        let home = Home {
            names: [("sensor.gone".to_owned(), "Weg".to_owned())].into(),
            ..Home::default()
        };
        let describe = |id| {
            let description = describe(Some(&devices), &home, id);
            (description.name, description.detail, description.is_missing)
        };
        let expected = |name: &str, detail: &str, missing| (name.into(), detail.into(), missing);
        assert_eq!(describe("climate.bad"), expected("Heizung", "Bad", false));
        assert_eq!(
            describe("light.hidden"),
            expected("Versteckt", "Bad · in Home Assistant ausgeblendet", false)
        );
        assert_eq!(
            describe("sensor.off"),
            expected("Aus", "Kein Raum · in Home Assistant nicht aktiv", false)
        );
        let missing = "In Home Assistant nicht gefunden";
        assert_eq!(
            describe("light.gone"),
            expected("light.gone", missing, true)
        );
        assert_eq!(
            describe("sensor.gone"),
            expected("sensor.gone", missing, true)
        );
        assert!(
            devices
                .available
                .iter()
                .all(|d| d.listed.id != "light.hidden")
        );
    }

    #[test]
    fn without_home_assistant_there_are_names_and_ids() {
        let home = Home {
            names: [("light.a".to_owned(), "Esstisch".to_owned())].into(),
            ..Home::default()
        };
        let describe = |id| describe(None, &home, id);
        let own = describe("light.a");
        assert_eq!(
            (own.name.as_str(), own.detail.as_str()),
            ("light.a", "light.a")
        );
        // The ID is there already, in place of the name.
        let other = describe("sensor.b");
        assert_eq!(
            (other.name.as_str(), other.detail.as_str()),
            ("sensor.b", "Sensor")
        );
        assert!(!own.is_missing && !other.is_missing);
    }
}
