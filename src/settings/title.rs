//! What the steps are called that can be undone.

use crate::fl;

/// A text about something with this name, or the one for something without. A name
/// from elsewhere may be too long.
macro_rules! named {
    ($text:literal, $name:expr $(, $argument:ident = $value:expr)*) => {{
        let name = $crate::settings::keys::rules::short_name($name);
        let named = if name.is_empty() { "no" } else { "yes" };
        $crate::fl!($text, named = named, name = name $(, $argument = $value)*)
    }};
}
pub(super) use named;

/// Names a step for the user and tells it from others, whatever the language.
/// With the name of the key, page or device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Title {
    /// No step yet, as the text is not valid.
    Typing,
    /// Not exactly one change by the user.
    Several,
    KeyAdded(String),
    KeyChanged(String),
    KeyIcon(String),
    KeyDuplicated(String),
    KeyMoved(String),
    KeyDeleted(String),
    KeyRenamed,
    KeyArguments,
    /// The key has to be held from now on.
    KeyHold,
    /// It does not have to be held any more.
    KeyTap,
    PageAdded,
    PageRenamed,
    PageMoved(String),
    PageDeleted(String),
    DeviceAdded(String),
    DeviceRenamed,
    DeviceMoved(String),
    DeviceRemoved(String),
}

impl Title {
    pub fn text(&self) -> String {
        match self {
            Self::Typing => fl!("step-typing"),
            Self::Several => fl!("step-several"),
            Self::KeyAdded(name) => named!("step-key-added", name),
            Self::KeyChanged(name) => named!("step-key-changed", name),
            Self::KeyIcon(name) => named!("step-key-icon", name),
            Self::KeyDuplicated(name) => named!("step-key-duplicated", name),
            Self::KeyMoved(name) => named!("step-key-moved", name),
            Self::KeyDeleted(name) => named!("step-key-deleted", name),
            Self::KeyRenamed => fl!("step-key-renamed"),
            Self::KeyArguments => fl!("step-key-arguments"),
            Self::KeyHold => fl!("step-key-hold"),
            Self::KeyTap => fl!("step-key-tap"),
            Self::PageAdded => fl!("step-page-added"),
            Self::PageRenamed => fl!("step-page-renamed"),
            Self::PageMoved(name) => named!("step-page-moved", name),
            Self::PageDeleted(name) => named!("step-page-deleted", name),
            Self::DeviceAdded(name) => named!("step-device-added", name),
            Self::DeviceRenamed => fl!("step-device-renamed"),
            Self::DeviceMoved(name) => named!("step-device-moved", name),
            Self::DeviceRemoved(name) => named!("step-device-removed", name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    #[test]
    fn a_title_names_what_has_a_name() {
        type Make = fn(String) -> Title;
        let titles: [(Make, [&str; 2], [&str; 2]); 11] = [
            (Title::KeyAdded, ["Key", "added"], ["Taste", "hinzugefügt"]),
            (Title::KeyChanged, ["Key", "changed"], ["Taste", "geändert"]),
            (
                Title::KeyIcon,
                ["Icon of key", "changed"],
                ["Taste", "mit anderem Symbol"],
            ),
            (
                Title::KeyDuplicated,
                ["Key", "duplicated"],
                ["Taste", "verdoppelt"],
            ),
            (Title::KeyMoved, ["Key", "moved"], ["Taste", "verschoben"]),
            (Title::KeyDeleted, ["Key", "deleted"], ["Taste", "gelöscht"]),
            (Title::PageMoved, ["Page", "moved"], ["Seite", "verschoben"]),
            (
                Title::PageDeleted,
                ["Page", "deleted"],
                ["Seite", "gelöscht"],
            ),
            (
                Title::DeviceAdded,
                ["Device", "added"],
                ["Gerät", "hinzugefügt"],
            ),
            (
                Title::DeviceMoved,
                ["Device", "moved"],
                ["Gerät", "verschoben"],
            ),
            (
                Title::DeviceRemoved,
                ["Device", "removed"],
                ["Gerät", "entfernt"],
            ),
        ];
        for (make, en, de) in titles {
            let text = |name: &str| make(name.into()).text();
            let _english = speak(Language::En);
            let [before, after] = en;
            for name in ["Chromium", "{x}", "no", "yes"] {
                assert_eq!(text(name), format!("{before} “{name}” {after}"));
            }
            assert!(
                text(" ").to_lowercase().contains("unnamed "),
                "{}",
                text(" ")
            );
            assert!(!text("").contains('“'));
            drop(_english);
            let _german = speak(Language::De);
            let [before, after] = de;
            assert_eq!(text("Chromium"), format!("{before} „Chromium“ {after}"));
            assert_eq!(text(" "), format!("{before} ohne Namen {after}"));
        }
    }

    #[test]
    fn a_long_name_does_not_make_a_title_too_long() {
        for language in [Language::En, Language::De] {
            let _language = speak(language);
            let text = Title::KeyDeleted("x".repeat(100)).text();
            assert!(text.chars().count() < 60, "{text}");
            assert!(text.contains('…'), "{text}");
        }
    }
}
