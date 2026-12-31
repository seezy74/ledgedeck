//! Lights, climate and sensors of Home Assistant, through its WebSocket.

pub mod client;
pub mod connection;
pub mod list;
pub mod login;
pub mod protocol;
pub mod setup;

use std::time::Duration;

use tokio::time::Instant;

use crate::config::Home;

/// What the [`Login`](login::Login) is filed under in the keyring.
pub const KIND: &str = "home-assistant";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Climate,
    Light,
    Sensor,
}

impl Kind {
    /// What the ID says it is. `None` if the deck cannot show it.
    pub fn of(id: &str) -> Option<Self> {
        let (domain, name) = id.split_once('.')?;
        [Self::Climate, Self::Light, Self::Sensor]
            .into_iter()
            .find(|kind| kind.domain() == domain && !name.is_empty())
    }

    /// The part of an ID before the point.
    pub fn domain(self) -> &'static str {
        match self {
            Self::Climate => "climate",
            Self::Light => "light",
            Self::Sensor => "sensor",
        }
    }
}

/// What Home Assistant has confirmed. `None` is whatever it does not know; a
/// device that cannot be reached or does not exist has nothing but `None`.
/// Only valid while the link is `Online`.
#[derive(Debug, Clone, PartialEq)]
pub enum EntityState {
    Light {
        id: String,
        name: String,
        on: Option<bool>,
        /// Percent, at least 1. Home Assistant gives none for a light that is off.
        brightness: Option<u8>,
        dimmable: bool,
    },
    Climate {
        id: String,
        name: String,
        current: Option<f64>,
        /// Also `None` for devices that keep a range instead of one temperature.
        target: Option<f64>,
        /// More than 0.
        step: f64,
        min: f64,
        max: f64,
        on: Option<bool>,
        can_switch: bool,
    },
    Sensor {
        id: String,
        name: String,
        /// As Home Assistant writes it, with a point in numbers.
        value: Option<String>,
        unit: Option<String>,
    },
}

/// All of them do nothing while the state of the device is unknown.
#[derive(Debug, Clone, PartialEq)]
pub enum HassCmd {
    /// Switches the light over from the state in which the user has seen it.
    /// Does nothing if that is no longer the confirmed one.
    ToggleLight {
        id: String,
        seen: bool,
    },
    /// Percent; 0 switches the light off.
    Dim(String, u8),
    SetTarget(String, f64),
    SwitchClimate(String, bool),
}

impl HassCmd {
    fn target(&self) -> (Kind, &str) {
        match self {
            Self::ToggleLight { id, .. } | Self::Dim(id, _) => (Kind::Light, id),
            Self::SetTarget(id, _) | Self::SwitchClimate(id, _) => (Kind::Climate, id),
        }
    }
}

/// Messages to the integration.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// With the moment at which the user has given it.
    Command(HassCmd, Instant),
    /// Forget what is known, ask Home Assistant and report again.
    Refresh,
    /// `[home]` from the configuration, whether it has changed or not.
    Configured(Option<Home>),
    /// `ledgedeck setup home-assistant` has stored a new token for this address.
    NewLogin(String),
}

/// The configured entities in the order in which the deck shows them.
pub fn entities(home: &Home) -> Vec<(Kind, String)> {
    let known = |id: &String| Some((Kind::of(id)?, id.clone()));
    home.entities.iter().filter_map(known).collect()
}

/// The closest multiple of `step` within the limits. A limit itself is kept,
/// whether it is a multiple or not.
pub fn on_grid(value: f64, step: f64, min: f64, max: f64) -> f64 {
    let value = value.clamp(min, max);
    if value == min || value == max {
        return value;
    }
    let value = (value / step).round() * step;
    // Without the tail that a step like 0.1 leaves behind.
    let value = (value * 1000.0).round() / 1000.0;
    value.clamp(min, max)
}

/// The next target above or below `from` that the device accepts. `None` at
/// the limit.
pub fn next_target(from: f64, up: bool, step: f64, min: f64, max: f64) -> Option<f64> {
    /// Keeps a value on the grid from counting as just beside it.
    const TOLERANCE: f64 = 1e-6;
    let steps = from / step;
    let steps = if up {
        (steps + TOLERANCE).floor() + 1.0
    } else {
        (steps - TOLERANCE).ceil() - 1.0
    };
    let next = on_grid(steps * step, step, min, max);
    let closer = if up { next > from } else { next < from };
    closer.then_some(next)
}

/// Lets a value through at most once per interval and keeps the latest of the
/// others.
#[derive(Debug, Clone)]
pub struct Throttle {
    interval: Duration,
    last: Option<Instant>,
    waiting: Option<u8>,
}

impl Throttle {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: None,
            waiting: None,
        }
    }

    /// Returns the value if it may be sent now. Otherwise it waits for
    /// [`finish`](Self::finish), in place of the one before it.
    pub fn push(&mut self, value: u8, now: Instant) -> Option<u8> {
        if self.last.is_some_and(|last| now < last + self.interval) {
            self.waiting = Some(value);
            return None;
        }
        self.waiting = None;
        self.last = Some(now);
        Some(value)
    }

    /// When the waiting value may be sent, `None` if there is none.
    pub fn due(&self) -> Option<Instant> {
        self.waiting.and(self.last).map(|last| last + self.interval)
    }

    /// Takes the waiting value and counts it as sent when it was due.
    pub fn finish(&mut self) -> Option<u8> {
        self.last = self.due().or(self.last);
        self.waiting.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL: Duration = Duration::from_millis(200);

    #[test]
    fn twenty_values_in_a_second_become_five_and_the_last() {
        let begin = Instant::now();
        let mut throttle = Throttle::new(INTERVAL);
        let mut sent = Vec::new();
        for step in 0..20 {
            let now = begin + step * Duration::from_millis(50);
            sent.extend(throttle.push(step as u8, now));
        }
        assert_eq!(sent, [0, 4, 8, 12, 16]);
        assert_eq!(throttle.due(), Some(begin + 5 * INTERVAL));
        assert_eq!(throttle.finish(), Some(19));
        assert_eq!((throttle.finish(), throttle.due()), (None, None));
        // The last one counts as well.
        assert_eq!(throttle.push(50, begin + 5 * INTERVAL), None);
        assert_eq!(throttle.push(51, begin + 6 * INTERVAL), Some(51));
        assert_eq!(throttle.finish(), None);
    }

    #[test]
    fn single_values_pass_at_once() {
        let begin = Instant::now();
        let mut throttle = Throttle::new(INTERVAL);
        assert_eq!(throttle.push(1, begin), Some(1));
        assert_eq!(throttle.finish(), None);
        assert_eq!(throttle.push(2, begin + INTERVAL), Some(2));
    }

    #[test]
    fn a_step_leads_to_the_next_multiple() {
        let (min, max) = (4.5, 30.5);
        for (from, step, down, up) in [
            (21.0, 0.5, Some(20.5), Some(21.5)),
            (21.3, 0.5, Some(21.0), Some(21.5)),
            (21.4, 0.1, Some(21.3), Some(21.5)),
            // Three tenths are not quite that in binary.
            (20.3, 0.1, Some(20.2), Some(20.4)),
            (5.0, 1.0, Some(4.5), Some(6.0)),
            (30.0, 1.0, Some(29.0), Some(30.5)),
            (4.5, 1.0, None, Some(5.0)),
            (30.5, 0.5, Some(30.0), None),
            // Outside of the limits only the way back is open.
            (40.0, 0.5, Some(30.5), None),
            (0.0, 0.5, None, Some(4.5)),
        ] {
            let next = |up| next_target(from, up, step, min, max);
            assert_eq!((next(false), next(true)), (down, up), "{from} {step}");
            for shown in [down, up].into_iter().flatten() {
                assert_eq!(on_grid(shown, step, min, max), shown);
            }
        }
        // A step that is wider than the range.
        assert_eq!(next_target(20.0, true, 50.0, 10.0, 30.0), Some(30.0));
        assert_eq!(next_target(20.0, false, 50.0, 10.0, 30.0), Some(10.0));
    }

    #[test]
    fn entities_keep_their_order_and_know_their_kind() {
        let ids = ["sensor.a", "light.b", "climate.a", "light.a"];
        let home = Home {
            entities: ids.map(str::to_owned).into(),
            ..Home::default()
        };
        let expected = [
            (Kind::Sensor, "sensor.a"),
            (Kind::Light, "light.b"),
            (Kind::Climate, "climate.a"),
            (Kind::Light, "light.a"),
        ];
        assert_eq!(
            entities(&home),
            expected.map(|(kind, id)| (kind, id.to_owned()))
        );
        for id in ["", "light", "light.", "switch.a", "binary_sensor.a"] {
            assert_eq!(Kind::of(id), None, "{id}");
        }
    }
}
