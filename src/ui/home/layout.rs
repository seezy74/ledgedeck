//! Where the devices are in the zone. The settings window counts with the same
//! numbers to say what is visible without swiping.

use std::ops::Range;

use crate::hass::Kind;
use crate::ui::{GAP, HEIGHT, MARGIN};

pub const CLIMATE: i32 = 120;
pub const LIGHT: i32 = 76;
pub const SENSOR: i32 = 64;
/// How much of the list is visible. The lower margin is that of `.side` in the
/// style sheet, the upper one that of `.zones`.
const VISIBLE: i32 = HEIGHT - 2 * MARGIN;

fn height(kind: Kind) -> i32 {
    match kind {
        Kind::Climate => CLIMATE,
        Kind::Light => LIGHT,
        Kind::Sensor => SENSOR,
    }
}

/// Two sensors that follow each other share a row. Everything else has one of
/// its own.
pub fn rows(kinds: &[Kind]) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    while start < kinds.len() {
        let is_pair = kinds[start..].starts_with(&[Kind::Sensor; 2]);
        let end = start + if is_pair { 2 } else { 1 };
        rows.push(start..end);
        start = end;
    }
    rows
}

/// How many devices are completely visible as long as nobody swipes.
pub fn visible(kinds: &[Kind]) -> usize {
    let mut bottom = -GAP;
    let is_visible = |row: &Range<usize>| {
        bottom += GAP + height(kinds[row.start]);
        bottom <= VISIBLE
    };
    let rows = rows(kinds).into_iter().take_while(is_visible);
    rows.last().map_or(0, |row| row.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// c, l and s for the three kinds.
    fn kinds(text: &str) -> Vec<Kind> {
        let kind = |letter| match letter {
            'c' => Kind::Climate,
            'l' => Kind::Light,
            _ => Kind::Sensor,
        };
        text.chars().map(kind).collect()
    }

    #[test]
    fn neighbouring_sensors_share_a_row() {
        for (text, expected) in [
            ("ssslsccss", "ss s l s c c ss"),
            ("ssss", "ss ss"),
            ("lsl", "l s l"),
            ("", ""),
        ] {
            let rows: Vec<_> = rows(&kinds(text))
                .into_iter()
                .map(|row| &text[row])
                .collect();
            assert_eq!(rows.join(" "), expected);
        }
    }

    #[test]
    fn what_does_not_fit_completely_needs_a_swipe() {
        for (text, count) in [
            ("", 0),
            ("llllll", 5),
            // 120 + 4 * (12 + 76) = 472, and the next one would end at 560.
            ("cllllllssss", 5),
            ("cccc", 3),
            // Seven rows of 64 are 520 high with their gaps.
            ("ssssssssssssss", 12),
            // These rows end at 120, 252, 340, 428 and 504.
            ("ccllssl", 6),
            // One sensor more in the row that is there anyway.
            ("ccllsl", 5),
            ("ssl", 3),
        ] {
            assert_eq!(visible(&kinds(text)), count, "{text}");
        }
    }

    #[test]
    fn a_pair_is_visible_or_not_as_a_whole() {
        assert_eq!(visible(&kinds("cllllss")), 5);
        assert_eq!(visible(&kinds("ccllssss")), 6);
    }
}
