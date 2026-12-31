//! What happens to the devices on the deck, without any widgets. A function that
//! changes the configuration leaves it alone if it returns a reason.

use crate::config::{Config, Home, MAX_NAME};
use crate::fl;
use crate::settings::keys::rules::Gap;

/// Where the keyboard moves a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Top,
    Bottom,
}

impl Way {
    /// The number of a device afterwards, `None` if it stays where it is.
    pub fn landing(self, from: usize, count: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        let to = match self {
            Self::Up => from.saturating_sub(1),
            Self::Down => (from + 1).min(last),
            Self::Top => 0,
            Self::Bottom => last,
        };
        (to != from).then_some(to)
    }
}

/// The configuration of Home Assistant and the number of the device in it.
fn home_with<'a>(config: &'a mut Config, id: &str) -> Result<(&'a mut Home, usize), String> {
    let home = config.home.as_mut().ok_or_else(|| fl!("device-gone"))?;
    let position = home.entities.iter().position(|other| other == id);
    Ok((home, position.ok_or_else(|| fl!("device-gone"))?))
}

/// Puts a device at the end.
pub fn add(config: &mut Config, id: &str) -> Result<(), String> {
    let entities = &mut config.home.get_or_insert_default().entities;
    if entities.iter().any(|other| other == id) {
        return Err(fl!("device-there"));
    }
    entities.push(id.to_owned());
    Ok(())
}

/// Removes a device and its name. Returns the number it had.
pub fn remove(config: &mut Config, id: &str) -> Result<usize, String> {
    let (home, position) = home_with(config, id)?;
    home.entities.remove(position);
    home.names.remove(id);
    Ok(position)
}

/// What the deck calls the device. Without a text that is what Home Assistant
/// calls it.
pub fn rename(config: &mut Config, id: &str, text: &str) -> Result<(), String> {
    let (home, _) = home_with(config, id)?;
    let name = text.trim();
    if name.chars().count() > MAX_NAME {
        return Err(fl!("name-too-long", most = MAX_NAME));
    }
    if name.is_empty() {
        home.names.remove(id);
    } else {
        home.names.insert(id.to_owned(), name.to_owned());
    }
    Ok(())
}

/// Moves a device so that it has the number `to` afterwards.
pub fn move_to(config: &mut Config, id: &str, to: usize) -> Result<(), String> {
    let (home, from) = home_with(config, id)?;
    let moved = home.entities.remove(from);
    let to = to.min(home.entities.len());
    home.entities.insert(to, moved);
    Ok(())
}

/// The device to show after a change from elsewhere, such as undo: a new one, or
/// the one that is in another place.
pub fn changed<'a>(old: &'a [String], new: &'a [String]) -> Option<&'a str> {
    if let Some(added) = new.iter().find(|id| !old.contains(id)) {
        return Some(added);
    }
    let first = old.iter().zip(new).position(|(old, new)| old != new)?;
    let (gone, come) = (&old[first], &new[first]);
    if !new.contains(gone) {
        return None;
    }
    // One of the two has moved, and without it the rest is the same.
    let without =
        |list: &'a [String], id: &'a String| list.iter().filter(move |other| *other != id);
    if without(old, come).eq(without(new, come)) {
        Some(come)
    } else {
        Some(gone)
    }
}

/// The gap that is nearest to a point in a list, by the middles of its rows.
/// `None` if there are no rows.
pub fn gap_at(y: f64, middles: &[f64]) -> Option<Gap> {
    let last = middles.len().checked_sub(1)?;
    let below = middles.iter().position(|middle| y < *middle);
    Some(Gap {
        neighbour: below.unwrap_or(last),
        is_behind: below.is_none(),
    })
}

/// How fast a list moves while something is dragged at this height, in parts of
/// the full speed. Negative is up.
pub fn edge_speed(y: f64, height: f64, edge: f64) -> f64 {
    if y < edge {
        ((y - edge) / edge).max(-1.0)
    } else {
        ((y - (height - edge)) / edge).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{default_text, parse, validate};
    use crate::i18n::Language;

    fn config(ids: &[&str]) -> Config {
        let mut config = parse(default_text(Language::En)).unwrap();
        config.home = Some(Home {
            url: None,
            entities: ids.iter().map(|id| id.to_string()).collect(),
            names: Default::default(),
        });
        config
    }

    fn ids(config: &Config) -> String {
        let home = config.home.as_ref().unwrap();
        let ids: Vec<_> = home.entities.iter().map(|id| &id[id.len() - 1..]).collect();
        ids.concat()
    }

    fn name<'a>(config: &'a Config, id: &str) -> Option<&'a str> {
        config.home.as_ref()?.names.get(id).map(String::as_str)
    }

    #[test]
    fn a_new_device_comes_last_and_only_once() {
        let mut config = config(&["light.a"]);
        add(&mut config, "sensor.b").unwrap();
        assert_eq!(ids(&config), "ab");
        let before = config.clone();
        assert!(add(&mut config, "light.a").unwrap_err().contains("already"));
        assert_eq!(config, before);
        // The first one of all.
        config.home = None;
        add(&mut config, "sensor.b").unwrap();
        assert_eq!(ids(&config), "b");
    }

    #[test]
    fn a_device_takes_its_name_along() {
        let mut config = config(&["light.a", "light.b", "light.c"]);
        rename(&mut config, "light.b", "Esstisch").unwrap();
        assert_eq!(remove(&mut config, "light.b"), Ok(1));
        assert_eq!(
            (ids(&config).as_str(), name(&config, "light.b")),
            ("ac", None)
        );
        validate(&config).unwrap();
        remove(&mut config, "light.b").unwrap_err();
        add(&mut config, "light.b").unwrap();
        assert_eq!(name(&config, "light.b"), None);
        // Unless the file has a name for it already.
        let home = config.home.as_mut().unwrap();
        home.names.insert("light.x".into(), "Diele".into());
        add(&mut config, "light.x").unwrap();
        assert_eq!(name(&config, "light.x"), Some("Diele"));
    }

    #[test]
    fn a_name_is_trimmed_and_an_empty_one_is_none() {
        let mut config = config(&["light.a"]);
        rename(&mut config, "light.a", "  Esstisch ").unwrap();
        assert_eq!(name(&config, "light.a"), Some("Esstisch"));
        rename(&mut config, "light.a", &"ü".repeat(40)).unwrap();
        let before = config.clone();
        let reason = rename(&mut config, "light.a", &"ü".repeat(41)).unwrap_err();
        assert!(reason.contains("40"), "{reason}");
        rename(&mut config, "light.gone", "x").unwrap_err();
        assert_eq!(config, before);
        validate(&config).unwrap();
        for empty in ["", " \t"] {
            rename(&mut config, "light.a", "x").unwrap();
            rename(&mut config, "light.a", empty).unwrap();
            assert_eq!(name(&config, "light.a"), None);
        }
    }

    #[test]
    fn devices_move_with_their_names() {
        for (id, to, expected) in [
            ("sensor.c", 0, "cabd"),
            ("light.a", 3, "bcda"),
            ("light.b", 1, "abcd"),
            ("light.b", 9, "acdb"),
        ] {
            let mut config = config(&["light.a", "light.b", "sensor.c", "sensor.d"]);
            rename(&mut config, id, "Name").unwrap();
            move_to(&mut config, id, to).unwrap();
            assert_eq!(ids(&config), expected);
            assert_eq!(name(&config, id), Some("Name"));
        }
        move_to(&mut config(&["light.a"]), "light.b", 0).unwrap_err();
    }

    #[test]
    fn the_keyboard_moves_by_one_or_to_the_ends() {
        use Way::{Bottom, Down, Top, Up};
        for (way, from, to) in [
            (Up, 2, Some(1)),
            (Up, 0, None),
            (Down, 2, Some(3)),
            (Down, 4, None),
            (Top, 4, Some(0)),
            (Top, 0, None),
            (Bottom, 0, Some(4)),
            (Bottom, 4, None),
        ] {
            assert_eq!(way.landing(from, 5), to, "{way:?} {from}");
        }
        assert_eq!(Down.landing(0, 0), None);
    }

    #[test]
    fn after_undo_the_changed_device_is_shown() {
        let list = |text: &str| -> Vec<String> { text.chars().map(String::from).collect() };
        for (old, new, expected) in [
            ("abc", "abc", None),
            ("ac", "abc", Some("b")),
            // Nothing is left of it.
            ("abc", "ac", None),
            ("abcd", "dabc", Some("d")),
            ("dabc", "abcd", Some("d")),
            ("abcd", "acbd", Some("c")),
            ("", "ab", Some("a")),
        ] {
            assert_eq!(changed(&list(old), &list(new)), expected, "{old} {new}");
        }
    }

    #[test]
    fn a_dropped_device_lands_at_the_nearest_gap() {
        // The line between the second and the third row takes some room.
        let middles = [30.0, 90.0, 180.0];
        for (y, from, landing) in [
            (-5.0, 2, Some(0)),
            (29.0, 0, None),
            (80.0, 0, None),
            (100.0, 0, Some(1)),
            (170.0, 0, Some(1)),
            (181.0, 0, Some(2)),
            (999.0, 2, None),
        ] {
            let gap = gap_at(y, &middles).unwrap();
            assert_eq!(gap.landing(Some(from)), landing, "{y} {from}");
        }
        assert_eq!(gap_at(1.0, &[]), None);
    }

    #[test]
    fn a_dragged_device_moves_the_list_at_its_edges() {
        let speed = |y| edge_speed(y, 400.0, 40.0);
        assert_eq!(speed(200.0), 0.0);
        assert_eq!(speed(40.0), 0.0);
        assert_eq!(speed(360.0), 0.0);
        assert_eq!(speed(20.0), -0.5);
        assert_eq!(speed(390.0), 0.75);
        assert_eq!(speed(-100.0), -1.0);
        assert_eq!(speed(500.0), 1.0);
    }
}
