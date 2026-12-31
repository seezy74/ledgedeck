//! How values of Home Assistant are written on the deck.

use crate::fl;
use crate::i18n::{self, written};

/// Stands for every value that is not known.
pub const UNKNOWN: &str = "–";
/// Narrow, and no line break between a number and its unit.
const SPACE: char = '\u{202f}';

/// The value of a sensor. A unit without a number is an unknown value.
pub fn format_value(value: &str, unit: Option<&str>) -> String {
    match unit {
        Some(unit) => {
            let decimals = match unit {
                "°C" | "°F" | "K" | "%" => 1,
                _ => 2,
            };
            let Some(number) = decimal(value, decimals) else {
                return UNKNOWN.into();
            };
            match unit {
                "%" => i18n::percent(&number, SPACE),
                _ => format!("{number}{SPACE}{unit}"),
            }
        }
        None if is_plain(value) => decimal(value, 2).unwrap_or_else(|| value.into()),
        None => translated(value),
    }
}

/// The well-known states of Home Assistant that are likely on a sensor.
fn translated(state: &str) -> String {
    match state {
        "" => UNKNOWN.into(),
        "on" => fl!("state-on"),
        "off" => fl!("state-off"),
        "open" => fl!("state-open"),
        "closed" => fl!("state-closed"),
        "home" => fl!("state-home"),
        "not_home" => fl!("state-not-home"),
        other => other.into(),
    }
}

/// Nothing but digits, with a sign and a point at most.
fn is_plain(number: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let number = number.strip_prefix('-').unwrap_or(number);
    match number.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(number),
    }
}

/// Keeps the digits as they were delivered unless there are too many decimals.
fn decimal(value: &str, most_decimals: usize) -> Option<String> {
    let number = value
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())?;
    let decimals = value
        .split_once('.')
        .map_or(0, |(_, decimals)| decimals.len());
    let text = if is_plain(value) && decimals <= most_decimals {
        value.to_owned()
    } else {
        format!("{number:.most_decimals$}")
    };
    Some(written(&text))
}

pub fn temperature(value: f64) -> String {
    format_value(&format!("{value:.1}"), Some("°C"))
}

pub fn percent(value: u8) -> String {
    format_value(&value.to_string(), Some("%"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn with_unit(value: &str, unit: &str) -> String {
        format_value(value, Some(unit)).replace(SPACE, "_")
    }

    #[test]
    fn numbers_are_german_for_germans() {
        let _german = speak(Language::De);
        for (value, unit, text) in [
            ("21.4", "°C", "21,4_°C"),
            ("21.0", "°C", "21,0_°C"),
            ("21", "°C", "21_°C"),
            ("21.46", "°C", "21,5_°C"),
            ("-3.26", "°C", "-3,3_°C"),
            ("45", "%", "45_%"),
            ("45.678", "%", "45,7_%"),
            ("0.12", "%", "0,1_%"),
            ("1013.25", "hPa", "1013,25_hPa"),
            ("1013.256", "hPa", "1013,26_hPa"),
            ("2.50", "kWh", "2,50_kWh"),
            ("1e-05", "W", "0,00_W"),
            ("1e3", "W", "1000,00_W"),
            // Without a sign that means nothing.
            ("-0.04", "°C", "0,0_°C"),
            ("-0.0", "°C", "0,0_°C"),
            ("-0.004", "W", "0,00_W"),
            ("-0.4", "W", "-0,4_W"),
        ] {
            assert_eq!(with_unit(value, unit), text, "{value}");
        }
        // As many digits as there are, however long the number is.
        let long = "12345678901234567890.12";
        assert_eq!(with_unit(long, "B"), "12345678901234567890,12_B");
    }

    #[test]
    fn numbers_and_states_are_english_for_everybody_else() {
        let _english = speak(Language::En);
        for (value, unit, text) in [
            ("21.4", "°C", "21.4_°C"),
            ("-3.26", "°C", "-3.3_°C"),
            ("45", "%", "45%"),
            ("45.678", "%", "45.7%"),
            ("50", "°F", "50_°F"),
            ("1013.256", "hPa", "1013.26_hPa"),
            ("1e3", "W", "1000.00_W"),
            ("-0.04", "°C", "0.0_°C"),
        ] {
            assert_eq!(with_unit(value, unit), text, "{value}");
        }
        for (value, text) in [
            ("on", "On"),
            ("off", "Off"),
            ("open", "Open"),
            ("closed", "Closed"),
            ("home", "Home"),
            ("not_home", "Away"),
            ("Offene Tür", "Offene Tür"),
            ("0.98765", "0.99"),
            ("1.2.3", "1.2.3"),
        ] {
            assert_eq!(format_value(value, None), text, "{value}");
        }
        assert_eq!(temperature(21.0), "21.0\u{202f}°C");
        assert_eq!(percent(45), "45%");
    }

    #[test]
    fn a_unit_without_a_number_is_unknown() {
        for value in ["", "offen", "nan", "inf", "-inf", "21,4", "12 W"] {
            assert_eq!(with_unit(value, "W"), UNKNOWN, "{value}");
        }
    }

    #[test]
    fn values_without_a_unit() {
        let _german = speak(Language::De);
        for (value, text) in [
            ("on", "An"),
            ("off", "Aus"),
            ("open", "Offen"),
            ("closed", "Geschlossen"),
            ("home", "Zuhause"),
            ("not_home", "Unterwegs"),
            ("Offene Tür", "Offene Tür"),
            ("2026-01-02T03:04:05+00:00", "2026-01-02T03:04:05+00:00"),
            ("1.2.3", "1.2.3"),
            ("nan", "nan"),
            ("1e5", "1e5"),
            ("0.98", "0,98"),
            ("0.98765", "0,99"),
            ("007", "007"),
            ("", UNKNOWN),
        ] {
            assert_eq!(format_value(value, None), text, "{value}");
        }
    }

    #[test]
    fn numbers_of_the_deck_itself() {
        let _german = speak(Language::De);
        assert_eq!(temperature(21.0), "21,0\u{202f}°C");
        assert_eq!(temperature(-0.01), "0,0\u{202f}°C");
        assert_eq!(temperature(19.449), "19,4\u{202f}°C");
        assert_eq!(percent(45), "45\u{202f}%");
    }
}
