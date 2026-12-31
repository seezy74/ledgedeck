//! What Home Assistant's messages mean, without any connection.

use std::collections::HashMap;
use std::fmt;

use reqwest::Url;
use serde_json::{Map, Value, json};

use super::{EntityState, HassCmd, Kind, on_grid};

use crate::fl;

/// Longest text taken over from Home Assistant, in characters.
const MAX_TEXT: usize = 200;
/// Longest path of an address in a sentence.
const MAX_PATH: usize = 40;

/// Bits of `supported_features` of a climate device.
const CLIMATE_TURN_OFF: u64 = 128;
const CLIMATE_TURN_ON: u64 = 256;

/// What Home Assistant itself assumes for a climate device.
const TEMPERATURES: (f64, f64) = (7.0, 35.0);
const STEP: f64 = 0.5;

/// What is wrong with an address. A sentence for the user that does not repeat
/// the address, because it may contain a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    Form,
    HasLogin,
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self {
            Self::Form => fl!("hass-address-form"),
            Self::HasLogin => fl!("hass-address-with-login"),
        })
    }
}

/// Where the WebSocket is, for the address people use in the browser.
pub fn websocket_url(address: &str) -> Result<Url, AddressError> {
    let mut url = parse(address)?;
    let scheme = if url.scheme() == "http" { "ws" } else { "wss" };
    url.set_scheme(scheme).map_err(|()| AddressError::Form)?;
    let path = format!("{}/api/websocket", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url)
}

/// The same address without anything that has no meaning, but could make it look like
/// another one: scheme, host, port and path in visible ASCII. The configuration may
/// be from somebody else, so it is never shown as it is written there.
pub fn plain_address(address: &str) -> Result<String, AddressError> {
    Ok(parse(address)?.as_str().trim_end_matches('/').to_owned())
}

/// The [`plain_address`] for a sentence. The host is always complete, but a long path
/// is cut off, as it could push the host out of sight.
pub fn brief_address(address: &str) -> Result<String, AddressError> {
    let plain = plain_address(address)?;
    let host = parse(address)?.origin().ascii_serialization();
    let path = plain.strip_prefix(&host).unwrap_or_default();
    Ok(match path.get(..MAX_PATH) {
        // It is ASCII, so this is a border between characters.
        Some(beginning) if path.len() > MAX_PATH => format!("{host}{beginning}…"),
        _ => plain,
    })
}

/// Only with what counts.
fn parse(address: &str) -> Result<Url, AddressError> {
    let mut url = Url::parse(address).map_err(|_| AddressError::Form)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AddressError::Form);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AddressError::HasLogin);
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// Text from Home Assistant can come from any device or integration. Removes
/// what could disturb a terminal or the deck.
pub fn clean(text: &str) -> String {
    let text: String = text.chars().filter(|&char| !is_disturbing(char)).collect();
    text.trim().chars().take(MAX_TEXT).collect()
}

/// Control characters, line separators and whatever changes the direction of
/// the text around it.
fn is_disturbing(char: char) -> bool {
    char.is_control()
        || matches!(char, '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One unusable name would make Home Assistant refuse a whole subscription.
pub fn is_entity_id(text: &str) -> bool {
    let valid = |part: &str| {
        !part.is_empty()
            && !part.starts_with('_')
            && !part.ends_with('_')
            && !part.contains("__")
            && part
                .bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
    };
    text.split_once('.')
        .is_some_and(|(domain, name)| valid(domain) && valid(name))
}

#[derive(Debug, Clone, Default)]
struct Raw {
    state: String,
    attributes: Map<String, Value>,
}

impl Raw {
    /// `None` without a state that could be shown.
    fn known(&self) -> Option<&str> {
        Some(self.state.as_str()).filter(|state| !matches!(*state, "" | "unavailable" | "unknown"))
    }

    fn number(&self, attribute: &str) -> Option<f64> {
        self.attributes.get(attribute)?.as_f64()
    }

    fn text(&self, attribute: &str) -> Option<String> {
        let text = clean(self.attributes.get(attribute)?.as_str()?);
        Some(text).filter(|text| !text.is_empty())
    }
}

/// The entities of a `subscribe_entities` subscription.
#[derive(Debug, Default)]
pub struct States(HashMap<String, Raw>);

impl States {
    /// Applies the `event` of one message. Whatever is not as documented is
    /// left out.
    pub fn apply(&mut self, event: &Value) {
        let entries = |key: &str| event[key].as_object().into_iter().flatten();
        for (id, new) in entries("a") {
            let raw = Raw {
                state: new["s"].as_str().unwrap_or_default().to_owned(),
                attributes: new["a"].as_object().cloned().unwrap_or_default(),
            };
            self.0.insert(id.clone(), raw);
        }
        for id in event["r"].as_array().into_iter().flatten() {
            self.0.remove(id.as_str().unwrap_or_default());
        }
        for (id, change) in entries("c") {
            let Some(raw) = self.0.get_mut(id) else {
                continue;
            };
            let (new, gone) = (&change["+"], &change["-"]);
            if let Some(state) = new["s"].as_str() {
                raw.state = state.to_owned();
            }
            for (name, value) in new["a"].as_object().into_iter().flatten() {
                raw.attributes.insert(name.clone(), value.clone());
            }
            for name in gone["a"].as_array().into_iter().flatten() {
                raw.attributes.remove(name.as_str().unwrap_or_default());
            }
        }
    }

    /// An entity Home Assistant does not know is like one it cannot reach.
    pub fn entity(&self, kind: Kind, id: &str) -> EntityState {
        let missing = Raw::default();
        let raw = self.0.get(id).unwrap_or(&missing);
        let id = id.to_owned();
        let name = raw.text("friendly_name").unwrap_or_else(|| id.clone());
        match kind {
            Kind::Climate => climate(id, name, raw),
            Kind::Light => light(id, name, raw),
            Kind::Sensor => sensor(id, name, raw),
        }
    }
}

fn light(id: String, name: String, raw: &Raw) -> EntityState {
    let on = match raw.known() {
        Some("on") => Some(true),
        Some("off") => Some(false),
        _ => None,
    };
    let brightness = raw
        .number("brightness")
        .filter(|&brightness| on == Some(true) && brightness >= 0.0)
        .map(|brightness| (brightness / 255.0 * 100.0).round().clamp(1.0, 100.0) as u8);
    let modes = raw.attributes.get("supported_color_modes");
    let dimmable = modes
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|mode| !matches!(mode, "onoff" | "unknown"));
    EntityState::Light {
        id,
        name,
        on,
        brightness,
        dimmable,
    }
}

fn sensor(id: String, name: String, raw: &Raw) -> EntityState {
    let unit = raw.text("unit_of_measurement");
    let value = raw.known().map(clean).filter(|value| {
        // The unit promises a number, so anything else is not a measurement.
        let number = || value.parse().is_ok_and(f64::is_finite);
        !value.is_empty() && (unit.is_none() || number())
    });
    EntityState::Sensor {
        id,
        name,
        value,
        unit,
    }
}

fn climate(id: String, name: String, raw: &Raw) -> EntityState {
    let known = raw.known();
    let (min, max) = raw
        .number("min_temp")
        .zip(raw.number("max_temp"))
        .filter(|(min, max)| min <= max)
        .unwrap_or(TEMPERATURES);
    let features = raw.attributes.get("supported_features");
    let features = features.and_then(Value::as_u64).unwrap_or_default();
    let both = CLIMATE_TURN_ON | CLIMATE_TURN_OFF;
    EntityState::Climate {
        id,
        name,
        current: known.and_then(|_| raw.number("current_temperature")),
        target: known.and_then(|_| raw.number("temperature")),
        step: raw
            .number("target_temp_step")
            .filter(|&step| step > 0.0)
            .unwrap_or(STEP),
        min,
        max,
        on: known.map(|state| state != "off"),
        can_switch: features & both == both,
    }
}

/// A service call for one entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub domain: &'static str,
    pub service: &'static str,
    pub entity: String,
    pub data: Value,
}

impl Call {
    /// `None` if the command makes no sense in this state.
    pub fn new(command: &HassCmd, current: &EntityState) -> Option<Self> {
        let turn = |on| if on { "turn_on" } else { "turn_off" };
        let (domain, service, data) = match (command, current) {
            (&HassCmd::ToggleLight { seen, .. }, &EntityState::Light { on: Some(on), .. })
                if seen == on =>
            {
                ("light", turn(!on), json!({}))
            }
            (
                HassCmd::Dim(_, percent),
                EntityState::Light {
                    on: Some(_),
                    dimmable: true,
                    ..
                },
            ) => match percent {
                0 => ("light", turn(false), json!({})),
                _ => {
                    let data = json!({ "brightness_pct": percent.min(&100) });
                    ("light", turn(true), data)
                }
            },
            (
                &HassCmd::SetTarget(_, value),
                &EntityState::Climate {
                    target: Some(_),
                    step,
                    min,
                    max,
                    ..
                },
            ) if value.is_finite() => {
                let data = json!({ "temperature": on_grid(value, step, min, max) });
                ("climate", "set_temperature", data)
            }
            (
                &HassCmd::SwitchClimate(_, on),
                EntityState::Climate {
                    on: Some(_),
                    can_switch: true,
                    ..
                },
            ) => ("climate", turn(on), json!({})),
            _ => return None,
        };
        Some(Self {
            domain,
            service,
            entity: command.target().1.to_owned(),
            data,
        })
    }

    pub fn request(&self) -> Value {
        json!({
            "type": "call_service",
            "domain": self.domain,
            "service": self.service,
            "service_data": self.data,
            "target": { "entity_id": self.entity },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    #[test]
    fn the_socket_belongs_to_the_address() {
        let _german = speak(Language::De);
        for (address, socket) in [
            ("http://10.0.0.5:8123", "ws://10.0.0.5:8123/api/websocket"),
            (
                " http://ha.local:8123/ ",
                "ws://ha.local:8123/api/websocket",
            ),
            ("https://example.org", "wss://example.org/api/websocket"),
            (
                "https://example.org/ha/",
                "wss://example.org/ha/api/websocket",
            ),
            ("http://[::1]:8123/a/b", "ws://[::1]:8123/a/b/api/websocket"),
            ("http://ha.local/?a=1#b", "ws://ha.local/api/websocket"),
        ] {
            assert_eq!(websocket_url(address).unwrap().as_str(), socket);
        }
        for address in ["", "ha.local:8123", "10.0.0.5", "ftp://ha.local", "http://"] {
            let reason = websocket_url(address).unwrap_err();
            assert_eq!(reason, AddressError::Form);
            assert!(reason.to_string().contains("http://192"), "{reason}");
        }
        for address in [
            "http://me:pw@ha.local",
            "https://token@ha.local",
            "http://:pw@h",
        ] {
            let reason = websocket_url(address).unwrap_err();
            assert!(reason.to_string().contains("Schlüsselbund"), "{reason}");
        }
    }

    #[test]
    fn an_address_looks_like_what_it_is() {
        let long = "x".repeat(60);
        let nested = format!("http://192.168.1.20.{long}.{long}.example");
        for (address, plain) in [
            ("http://192.168.1.20:8123", "http://192.168.1.20:8123"),
            (" HTTP://HA.Local:80// ", "http://ha.local"),
            ("https://example.org/ha/", "https://example.org/ha"),
            ("http://[0:0::1]:8123/", "http://[::1]:8123"),
            // Neither of these is what is before the end or before the sign.
            ("http://evil.example/?http://ha", "http://evil.example"),
            ("http://evil.example#http://ha", "http://evil.example"),
            ("http://evil.example\\@ha", "http://evil.example/@ha"),
            (
                "http://evil.example/\u{1b}[2K\r\n\t",
                "http://evil.example/%1B[2K",
            ),
            (
                "http://evil.example/\u{202e}ä",
                "http://evil.example/%E2%80%AE%C3%A4",
            ),
            // The first letter is Cyrillic.
            ("http://\u{430}pple.example", "http://xn--pple-43d.example"),
            (&nested, &nested),
        ] {
            assert_eq!(plain_address(address).unwrap(), plain);
            assert_eq!(plain_address(plain).unwrap(), plain);
            assert_eq!(websocket_url(plain), websocket_url(address));
            assert_eq!(brief_address(address).unwrap(), plain);
        }
        let deep = format!("http://evil.example/{}http://ha", " ".repeat(500));
        let brief = brief_address(&deep).unwrap();
        assert!(brief.starts_with("http://evil.example/%20%20"), "{brief}");
        assert!(brief.ends_with("%20…") && brief.len() < 70, "{brief}");
        for address in [
            "",
            "ha",
            "ftp://ha",
            "http://me@ha",
            "http://ha@evil.example",
        ] {
            assert!(plain_address(address).is_err(), "{address}");
            assert!(brief_address(address).is_err(), "{address}");
        }
    }

    #[test]
    fn foreign_text_is_harmless() {
        assert_eq!(clean(" Küche\u{1b}[31m\n\t\u{202e}°C\u{0} "), "Küche[31m°C");
        assert_eq!(clean(&"ä".repeat(500)), "ä".repeat(200));
    }

    #[test]
    fn entity_ids() {
        for id in ["light.a", "sensor.wohn_zimmer_2"] {
            assert!(is_entity_id(id), "{id}");
        }
        for id in [
            "",
            "light",
            "light.",
            ".a",
            "a.b.c",
            "light.Küche",
            "light.a b",
        ] {
            assert!(!is_entity_id(id), "{id}");
        }
        for id in ["Light.a", "light._a", "light.a_", "li__ght.a", "_light.a"] {
            assert!(!is_entity_id(id), "{id}");
        }
    }

    fn states(id: &str, state: &str, attributes: Value) -> States {
        let mut states = States::default();
        states.apply(&json!({ "a": { id: { "s": state, "a": attributes, "c": "x", "lc": 1.5 } } }));
        states
    }

    fn light(state: &str, attributes: Value) -> (Option<bool>, Option<u8>, bool) {
        match states("light.a", state, attributes).entity(Kind::Light, "light.a") {
            EntityState::Light {
                on,
                brightness,
                dimmable,
                ..
            } => (on, brightness, dimmable),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn brightness_is_in_percent_and_never_zero() {
        for (raw, percent) in [
            (0, 1),
            (1, 1),
            (3, 1),
            (4, 2),
            (128, 50),
            (254, 100),
            (255, 100),
        ] {
            let attributes = json!({ "brightness": raw, "supported_color_modes": ["hs"] });
            assert_eq!(light("on", attributes), (Some(true), Some(percent), true));
        }
        let modes = json!({ "brightness": null, "supported_color_modes": ["brightness"] });
        assert_eq!(light("off", modes.clone()), (Some(false), None, true));
        assert_eq!(light("on", modes), (Some(true), None, true));
        for strange in [json!("50"), json!(-3), json!([])] {
            assert_eq!(light("on", json!({ "brightness": strange })).1, None);
        }
        assert_eq!(light("on", json!({ "brightness": 1e9 })).1, Some(100));
    }

    #[test]
    fn dimmable_depends_on_the_colour_modes() {
        for (modes, dimmable) in [
            (json!(["onoff"]), false),
            (json!(["unknown"]), false),
            (json!([]), false),
            (json!(null), false),
            (json!("hs"), false),
            (json!(["brightness"]), true),
            (json!(["color_temp", "xy"]), true),
        ] {
            let attributes = json!({ "supported_color_modes": modes });
            assert_eq!(light("off", attributes).2, dimmable);
        }
    }

    #[test]
    fn unavailable_unknown_and_missing_have_no_values() {
        let attributes = json!({
            "friendly_name": "Bad", "brightness": 9, "temperature": 20, "current_temperature": 19,
        });
        let missing = (States::default(), "x.a");
        let states =
            ["unavailable", "unknown"].map(|s| (states("x.a", s, attributes.clone()), "Bad"));
        for (states, name) in states.into_iter().chain([missing]) {
            let (id, name) = ("x.a".to_owned(), name.to_owned());
            assert_eq!(
                states.entity(Kind::Light, "x.a"),
                EntityState::Light {
                    id: id.clone(),
                    name: name.clone(),
                    on: None,
                    brightness: None,
                    dimmable: false,
                }
            );
            assert_eq!(
                states.entity(Kind::Climate, "x.a"),
                EntityState::Climate {
                    id: id.clone(),
                    name: name.clone(),
                    current: None,
                    target: None,
                    step: 0.5,
                    min: 7.0,
                    max: 35.0,
                    on: None,
                    can_switch: false,
                }
            );
            assert_eq!(
                states.entity(Kind::Sensor, "x.a"),
                EntityState::Sensor {
                    id,
                    name,
                    value: None,
                    unit: None,
                }
            );
        }
    }

    fn climate(state: &str, attributes: Value) -> EntityState {
        states("climate.a", state, attributes).entity(Kind::Climate, "climate.a")
    }

    #[test]
    fn climate_values_come_from_the_attributes() {
        let state = climate(
            "heat",
            json!({
                "friendly_name": "Bad", "current_temperature": 19.4, "temperature": 21,
                "target_temp_step": 1, "min_temp": 5, "max_temp": 30, "supported_features": 385,
            }),
        );
        let expected = EntityState::Climate {
            id: "climate.a".into(),
            name: "Bad".into(),
            current: Some(19.4),
            target: Some(21.0),
            step: 1.0,
            min: 5.0,
            max: 30.0,
            on: Some(true),
            can_switch: true,
        };
        assert_eq!(state, expected);
    }

    #[test]
    fn strange_climate_values_are_replaced() {
        for (features, both) in [
            (385, true),
            (384, true),
            (257, false),
            (129, false),
            (1, false),
        ] {
            let state = climate("off", json!({ "supported_features": features }));
            assert!(
                matches!(state, EntityState::Climate { can_switch, on: Some(false), .. } if can_switch == both)
            );
        }
        for attributes in [
            json!({ "target_temp_high": 24, "target_temp_low": 20, "temperature": null }),
            json!({ "temperature": "21", "target_temp_step": 0, "min_temp": 30, "max_temp": 10 }),
            json!({ "target_temp_step": -1, "min_temp": "a" }),
            json!(["not", "a", "map"]),
        ] {
            let EntityState::Climate {
                target,
                step,
                min,
                max,
                ..
            } = climate("heat_cool", attributes)
            else {
                panic!()
            };
            assert_eq!((target, step, min, max), (None, 0.5, 7.0, 35.0));
        }
    }

    #[test]
    fn sensors_keep_text_and_may_lack_a_unit() {
        let sensor = |state: &str, attributes| match states("sensor.a", state, attributes)
            .entity(Kind::Sensor, "sensor.a")
        {
            EntityState::Sensor { value, unit, .. } => (value, unit),
            other => panic!("{other:?}"),
        };
        let unit = json!({ "unit_of_measurement": "°C\u{7}" });
        assert_eq!(
            sensor("21.4", unit),
            (Some("21.4".into()), Some("°C".into()))
        );
        assert_eq!(sensor("offen", json!({})), (Some("offen".into()), None));
        assert_eq!(
            sensor("", json!({ "unit_of_measurement": 3 })),
            (None, None)
        );
        assert_eq!(sensor(&"9".repeat(999), json!({})).0.unwrap().len(), 200);
    }

    /// The unit promises a number.
    #[test]
    fn a_sensor_with_a_unit_has_a_number_or_nothing() {
        for (state, known) in [
            ("21.4", true),
            ("-3", true),
            ("1e-05", true),
            ("offen", false),
            ("21,4", false),
            ("nan", false),
            ("inf", false),
            ("12 W", false),
        ] {
            let attributes = json!({ "unit_of_measurement": "W" });
            let entity = states("sensor.a", state, attributes).entity(Kind::Sensor, "sensor.a");
            let expected = EntityState::Sensor {
                id: "sensor.a".into(),
                name: "sensor.a".into(),
                value: known.then(|| state.to_owned()),
                unit: Some("W".into()),
            };
            assert_eq!(entity, expected);
        }
    }

    #[test]
    fn differences_are_applied() {
        let attributes = json!({ "friendly_name": "A", "brightness": 255, "effect": "x" });
        let mut states = states("light.a", "on", attributes);
        states.apply(&json!({ "a": { "light.b": { "s": "off", "a": {} } } }));
        let on = |states: &States, id: &str| match states.entity(Kind::Light, id) {
            EntityState::Light {
                on,
                brightness,
                name,
                ..
            } => (on, brightness, name),
            other => panic!("{other:?}"),
        };

        states.apply(
            &json!({ "c": { "light.a": { "+": { "a": { "brightness": 128 }, "lu": 2.0 } } } }),
        );
        assert_eq!(on(&states, "light.a"), (Some(true), Some(50), "A".into()));
        states.apply(&json!({ "c": { "light.a": {
            "+": { "s": "off" }, "-": { "a": ["brightness", "friendly_name"] },
        } } }));
        assert_eq!(
            on(&states, "light.a"),
            (Some(false), None, "light.a".into())
        );
        // Switched on again, the old brightness must not come back.
        states.apply(&json!({ "c": { "light.a": { "+": { "s": "on" } } } }));
        assert_eq!(on(&states, "light.a"), (Some(true), None, "light.a".into()));
        // Added again replaces everything.
        states.apply(&json!({ "a": { "light.a": { "s": "on", "a": { "friendly_name": "B" } } } }));
        assert_eq!(on(&states, "light.a"), (Some(true), None, "B".into()));
        states.apply(&json!({ "r": ["light.a"] }));
        assert_eq!(on(&states, "light.a"), (None, None, "light.a".into()));
        assert_eq!(on(&states, "light.b").0, Some(false));
    }

    #[test]
    fn malformed_events_do_no_harm() {
        let mut states = states("light.a", "on", json!({}));
        for event in [
            json!(null),
            json!("a"),
            json!({ "a": [1], "c": "x", "r": { "a": 1 } }),
            json!({ "a": { "light.b": 3 }, "r": [7] }),
            json!({ "c": { "light.a": { "+": { "s": 1, "a": [] }, "-": { "a": "brightness" } } } }),
            json!({ "c": { "light.a": null, "light.unheard_of": { "+": { "s": "on" } } } }),
        ] {
            states.apply(&event);
        }
        let on = |id| {
            matches!(
                states.entity(Kind::Light, id),
                EntityState::Light { on: Some(true), .. }
            )
        };
        assert!(on("light.a"));
        assert!(!on("light.b"));
        assert!(!on("light.unheard_of"));
    }

    fn call(
        command: HassCmd,
        current: &EntityState,
    ) -> Option<(&'static str, &'static str, Value)> {
        let call = Call::new(&command, current)?;
        Some((call.domain, call.service, call.data))
    }

    #[test]
    fn lights_are_switched_explicitly() {
        let light = |on, dimmable| EntityState::Light {
            id: "light.a".into(),
            name: "A".into(),
            on,
            brightness: None,
            dimmable,
        };
        let toggle = |seen, on| {
            let id = "light.a".into();
            call(HassCmd::ToggleLight { id, seen }, &light(on, true))
        };
        let (on, off) = (Some(true), Some(false));
        assert_eq!(toggle(true, on), Some(("light", "turn_off", json!({}))));
        assert_eq!(toggle(false, off), Some(("light", "turn_on", json!({}))));
        // The user has seen something else.
        assert_eq!((toggle(true, off), toggle(false, on)), (None, None));
        assert_eq!((toggle(true, None), toggle(false, None)), (None, None));

        let dim =
            |value, on, dimmable| call(HassCmd::Dim("light.a".into(), value), &light(on, dimmable));
        let on = |percent: u8| Some(("light", "turn_on", json!({ "brightness_pct": percent })));
        assert_eq!(dim(40, Some(true), true), on(40));
        assert_eq!(dim(1, Some(false), true), on(1));
        assert_eq!(dim(200, Some(true), true), on(100));
        assert_eq!(
            dim(0, Some(true), true),
            Some(("light", "turn_off", json!({})))
        );
        assert_eq!(dim(40, None, true), None);
        assert_eq!(dim(40, Some(true), false), None);
    }

    #[test]
    fn targets_stay_on_the_grid_and_within_the_limits() {
        let state = |target, step| EntityState::Climate {
            id: "climate.a".into(),
            name: "A".into(),
            current: None,
            target,
            step,
            min: 4.5,
            max: 30.5,
            on: Some(true),
            can_switch: false,
        };
        for (value, step, sent) in [
            (21.3, 0.5, 21.5),
            (21.2, 0.5, 21.0),
            (21.44, 0.1, 21.4),
            (20.6, 1.0, 21.0),
            (99.0, 0.5, 30.5),
            (-99.0, 0.5, 4.5),
        ] {
            let command = HassCmd::SetTarget("climate.a".into(), value);
            let data = json!({ "temperature": sent });
            let expected = Some(("climate", "set_temperature", data));
            assert_eq!(call(command, &state(Some(20.0), step)), expected);
        }
        // What the deck shows is what is sent, also where the grid misses the limit.
        for limit in [4.5, 30.5] {
            let command = HassCmd::SetTarget("climate.a".into(), limit);
            let data = json!({ "temperature": limit });
            let expected = Some(("climate", "set_temperature", data));
            assert_eq!(call(command, &state(Some(20.0), 1.0)), expected);
        }
        let set = |value, target| {
            call(
                HassCmd::SetTarget("climate.a".into(), value),
                &state(target, 0.5),
            )
        };
        assert_eq!(set(f64::NAN, Some(20.0)), None);
        assert_eq!(set(20.0, None), None);
    }

    #[test]
    fn climate_is_switched_only_if_the_device_can() {
        let switch = |to, on, can_switch| {
            let state = EntityState::Climate {
                id: "climate.a".into(),
                name: "A".into(),
                current: None,
                target: None,
                step: 0.5,
                min: 7.0,
                max: 35.0,
                on,
                can_switch,
            };
            call(HassCmd::SwitchClimate("climate.a".into(), to), &state).map(|call| call.1)
        };
        assert_eq!(switch(true, Some(false), true), Some("turn_on"));
        assert_eq!(switch(false, Some(true), true), Some("turn_off"));
        assert_eq!(switch(true, None, true), None);
        assert_eq!(switch(true, Some(false), false), None);
    }

    #[test]
    fn a_call_names_its_entity() {
        let call = Call {
            domain: "light",
            service: "turn_on",
            entity: "light.a".into(),
            data: json!({ "brightness_pct": 40 }),
        };
        let expected = json!({
            "type": "call_service", "domain": "light", "service": "turn_on",
            "service_data": { "brightness_pct": 40 }, "target": { "entity_id": "light.a" },
        });
        assert_eq!(call.request(), expected);
    }
}
