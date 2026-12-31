//! A sensor: name and value, nothing to touch.

use std::cell::RefCell;

use gtk::prelude::*;

use super::mark::{Badge, Mark};
use super::text::{UNKNOWN, format_value};
use super::{GAP, Slot, WIDTH, layout, line};
use crate::fl;
use crate::hass::EntityState;
use crate::ui::set_class;

/// Two of them and the gap fill the zone.
const TILE_WIDTH: i32 = (WIDTH - GAP) / 2;
const MARK_SIZE: i32 = 18;

#[derive(Default)]
struct Sensor {
    online: bool,
    value: Option<String>,
    unit: Option<String>,
}

impl Sensor {
    fn set_online(&mut self, online: bool) {
        *self = Self {
            online,
            value: self.value.take().filter(|_| online),
            unit: self.unit.take(),
        };
    }

    fn update(&mut self, state: &EntityState) {
        if let EntityState::Sensor { value, unit, .. } = state {
            self.value.clone_from(value);
            self.unit.clone_from(unit);
        }
    }

    fn view(&self) -> View {
        let value = self.value.as_deref().filter(|_| self.online);
        let text = match value {
            Some(value) => format_value(value, self.unit.as_deref()),
            None if self.online => fl!("state-unavailable"),
            None => UNKNOWN.into(),
        };
        View {
            text,
            grey: value.is_none(),
            mark: (value.is_none() && self.online).then_some(Mark::Warning),
        }
    }
}

/// What the tile shows besides the name.
#[derive(Debug, PartialEq)]
struct View {
    text: String,
    grey: bool,
    mark: Option<Mark>,
}

pub struct SensorTile {
    tile: gtk::Box,
    name: gtk::Label,
    badge: Badge,
    value: gtk::Label,
    sensor: RefCell<Sensor>,
}

impl SensorTile {
    pub fn new() -> Self {
        let name = line("name");
        let value = line("value");
        let tile = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["home-tile", "sensor"])
            .width_request(TILE_WIDTH)
            .height_request(layout::SENSOR)
            // A single one in its row keeps its width.
            .hexpand(false)
            .build();
        let badge = Badge::new(MARK_SIZE);
        let row = gtk::Box::builder().css_classes(["reading"]).build();
        row.append(badge.widget());
        row.append(&value);
        tile.append(&name);
        tile.append(&row);
        let tile = Self {
            tile,
            name,
            badge,
            value,
            sensor: RefCell::default(),
        };
        tile.render();
        tile
    }

    fn render(&self) {
        let view = self.sensor.borrow().view();
        self.badge.show(view.mark);
        self.value.set_label(&view.text);
        set_class(&self.tile, "grey", view.grey);
    }
}

impl Slot for SensorTile {
    fn widget(&self) -> &gtk::Widget {
        self.tile.upcast_ref()
    }

    fn set_name(&self, name: &str) {
        self.name.set_label(name);
    }

    fn show(&self, state: Option<&EntityState>) {
        let mut sensor = self.sensor.borrow_mut();
        sensor.set_online(state.is_some());
        if let Some(state) = state {
            sensor.update(state);
        }
        drop(sensor);
        self.render();
    }
}

/// Whether a state is grey, its text and that nothing reacts.
#[cfg(test)]
pub fn try_out(state: &EntityState, online: bool) -> (bool, String, usize) {
    let mut sensor = Sensor::default();
    sensor.set_online(online);
    sensor.update(state);
    let view = sensor.view();
    (view.grey, view.text, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn state(value: Option<&str>, unit: Option<&str>) -> EntityState {
        EntityState::Sensor {
            id: "sensor.a".into(),
            name: "A".into(),
            value: value.map(str::to_owned),
            unit: unit.map(str::to_owned),
        }
    }

    #[test]
    fn a_sensor_shows_its_value_only_while_connected() {
        let _german = speak(Language::De);
        let mut sensor = Sensor::default();
        let unknown = View {
            text: "–".into(),
            grey: true,
            mark: None,
        };
        let known = |text: &str| View {
            text: text.into(),
            grey: false,
            mark: None,
        };
        let unreachable = View {
            text: "Nicht erreichbar".into(),
            grey: true,
            mark: Some(Mark::Warning),
        };
        assert_eq!(sensor.view(), unknown);
        // Reported before the link is complete.
        sensor.update(&state(Some("45.5"), Some("%")));
        assert_eq!(sensor.view(), unknown);
        sensor.set_online(true);
        assert_eq!(sensor.view(), known("45,5\u{202f}%"));
        sensor.update(&state(None, Some("%")));
        assert_eq!(sensor.view(), unreachable);
        sensor.update(&state(Some("open"), None));
        assert_eq!(sensor.view(), known("Offen"));
        sensor.set_online(false);
        assert_eq!(sensor.view(), unknown);
        // The old value does not come back with the link.
        sensor.set_online(true);
        assert_eq!(sensor.view(), unreachable);
    }
}
