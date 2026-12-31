//! The languages: how one is chosen, that both are complete and that no German
//! is left in the program.

#[path = "i18n/german.rs"]
mod german;
#[path = "i18n/literals.rs"]
mod literals;
#[path = "i18n/messages.rs"]
mod messages;

use std::collections::BTreeSet;

use ledgedeck::fl;
use ledgedeck::i18n::{Language, choose, decimal, language, speak};

use messages::{Messages, SLOT, languages};

fn chosen(vars: &[(&str, &str)]) -> Language {
    choose(|name| {
        let var = vars.iter().find(|(other, _)| *other == name);
        var.map(|(_, value)| value.to_string())
    })
}

#[test]
fn german_for_german_systems_and_english_for_all_others() {
    for (value, language) in [
        ("de_DE.UTF-8", Language::De),
        ("de_AT", Language::De),
        ("de", Language::De),
        ("de_DE@euro", Language::De),
        ("de-CH", Language::De),
        ("DE_de.utf8", Language::De),
        ("en_US.UTF-8", Language::En),
        ("fr_FR.UTF-8", Language::En),
        // Neither of them is German, whatever they begin with.
        ("den_CA", Language::En),
        ("C", Language::En),
        ("C.UTF-8", Language::En),
        ("POSIX", Language::En),
        ("", Language::En),
    ] {
        for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            assert_eq!(chosen(&[(name, value)]), language, "{name}={value}");
        }
    }
    assert_eq!(chosen(&[]), Language::En);
}

#[test]
fn the_variables_count_in_their_usual_order() {
    let (de, en) = ("de_DE.UTF-8", "en_US.UTF-8");
    for (vars, language) in [
        (&[("LC_ALL", en), ("LANG", de)][..], Language::En),
        (&[("LC_ALL", de), ("LANG", en)], Language::De),
        (&[("LC_ALL", en), ("LC_MESSAGES", de)], Language::En),
        (&[("LC_MESSAGES", de), ("LANG", en)], Language::De),
        // An empty one is as good as none.
        (&[("LC_ALL", ""), ("LANG", de)], Language::De),
        // For numbers, dates and so on, but not for texts.
        (&[("LANG", en), ("LC_NUMERIC", de)], Language::En),
        (&[("LC_CTYPE", de)], Language::En),
    ] {
        assert_eq!(chosen(vars), language, "{vars:?}");
    }
}

/// As gettext does it, and with it GTK.
#[test]
fn the_list_of_languages_comes_first_but_not_for_the_c_locale() {
    let (de, en) = ("de_DE.UTF-8", "en_US.UTF-8");
    for (list, lang, language) in [
        ("en:de", de, Language::En),
        ("de:en", en, Language::De),
        ("de_AT:en", en, Language::De),
        // The first one that there is.
        ("fr:de:en", en, Language::De),
        ("fr:it", de, Language::En),
        ("", de, Language::De),
        (":de", en, Language::De),
        ("de", "C", Language::En),
        ("de", "C.UTF-8", Language::En),
        ("de", "POSIX", Language::En),
        ("de", "", Language::En),
    ] {
        let vars = [("LANGUAGE", list), ("LANG", lang)];
        assert_eq!(chosen(&vars), language, "{vars:?}");
    }
    assert_eq!(chosen(&[("LANGUAGE", "de")]), Language::En);
}

/// Nothing in this program calls `init`.
#[test]
fn a_test_has_its_own_language() {
    assert_eq!(language(), Language::En);
    let german = speak(Language::De);
    assert_eq!(
        (language(), fl!("state-open")),
        (Language::De, "Offen".into())
    );
    let elsewhere = std::thread::spawn(|| (language(), fl!("state-open")));
    let expected = (Language::En, "Open".to_owned());
    assert_eq!(elsewhere.join().unwrap(), expected);
    drop(german);
    assert_eq!((language(), fl!("state-open")), expected);
}

#[test]
fn numbers_follow_the_language_of_the_texts() {
    for (value, places, en, de) in [
        (21.0, 1, "21.0", "21,0"),
        (-3.26, 1, "-3.3", "-3,3"),
        (1013.256, 2, "1013.26", "1013,26"),
        (1000.0, 0, "1000", "1000"),
        // Without a sign that means nothing.
        (-0.04, 1, "0.0", "0,0"),
        (-0.0, 0, "0", "0"),
    ] {
        for (language, text) in [(Language::En, en), (Language::De, de)] {
            let _language = speak(language);
            assert_eq!(decimal(value, places), text);
        }
    }
}

/// Names come from devices, programs and people.
#[test]
fn values_are_shown_as_they_are() {
    for name in [
        "{x}",
        "{ $name }",
        "{",
        "}}",
        "Lampe\n",
        " Rand ",
        "{\"\\u0041\"}",
        "[a] *b .c = d",
        "",
        "100",
        "1.50",
        "‏שלום",
        "a\u{2068}b",
    ] {
        for (language, before, after) in [
            (Language::En, "The device “", "” is no longer in the file."),
            (
                Language::De,
                "Das Gerät „",
                "“ gibt es in der Datei nicht mehr.",
            ),
        ] {
            let _language = speak(language);
            let text = fl!("merge-device-gone", name = name);
            assert_eq!(text, format!("{before}{name}{after}"));
        }
    }
}

/// Fluent would put them around every value.
#[test]
fn no_invisible_signs_come_with_a_value() {
    for language in [Language::En, Language::De] {
        let _language = speak(language);
        for text in [
            fl!("config-line", line = 3_usize, reason = "a"),
            fl!("discord-closed-code", code = 4006_i64),
            fl!("discord-done", mic = "muted", sound = "on"),
            fl!("login-question", name = "a"),
        ] {
            let invisible =
                |char| matches!(char, '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}');
            assert!(!text.contains(invisible), "{text:?}");
        }
    }
}

#[test]
fn all_languages_have_the_same_texts_and_arguments() {
    let en = Messages::read("en");
    let names = |messages: &Messages| -> Vec<String> {
        messages
            .0
            .iter()
            .map(|message| message.name.clone())
            .collect()
    };
    let distinct: BTreeSet<_> = names(&en).into_iter().collect();
    assert_eq!(distinct.len(), en.0.len(), "a name is used twice");
    for language in languages() {
        let other = Messages::read(&language);
        // Side by side they are easier to compare.
        assert_eq!(names(&en), names(&other), "{language}");
        for (en, other) in en.0.iter().zip(&other.0) {
            assert_eq!(en.arguments, other.arguments, "{language}: {}", en.name);
        }
    }
}

/// A different quote is easily overlooked.
#[test]
fn every_language_has_its_own_quotes() {
    for (language, opening, closing) in [("en", '“', '”'), ("de", '„', '“')] {
        for message in &Messages::read(language).0 {
            for text in &message.texts {
                let quotes = text.chars().filter(|char| "„“”‚‘’\"'".contains(*char));
                let mut expected = [opening, closing].into_iter().cycle();
                for quote in quotes {
                    // An apostrophe, and what has to be typed in like this.
                    if (language, quote) == ("en", '\'') || quote == '"' {
                        continue;
                    }
                    assert_eq!(Some(quote), expected.next(), "{text}");
                }
                assert_eq!(expected.next(), Some(opening), "{text}");
            }
        }
    }
}

/// What nobody uses any more should not be translated either.
#[test]
fn every_text_is_used() {
    let used: BTreeSet<String> = literals::now("src")
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    for message in Messages::read("en").0 {
        assert!(used.contains(&message.name), "{}", message.name);
    }
}

/// An argument that is missing or a loop would leave its mark in the text.
#[test]
fn no_text_is_empty_or_unfinished() {
    for language in languages() {
        for message in Messages::read(&language).0 {
            for text in message.texts {
                assert_eq!(text.trim(), text, "{}", message.name);
                assert!(!text.is_empty(), "{}", message.name);
                assert!(!text.contains(['{', '}']), "{}", message.name);
                assert_ne!(text, SLOT.to_string(), "{}", message.name);
            }
        }
    }
}

/// English has no space there, German has one.
#[test]
fn what_goes_on_ends_with_an_ellipsis() {
    for (language, has_space) in [("en", false), ("de", true)] {
        for message in Messages::read(language).0 {
            for text in message.texts {
                let count = |part| text.matches(part).count();
                let expected = if has_space { count("…") } else { 0 };
                assert_eq!(count(" …"), expected, "{}: {text}", message.name);
            }
        }
    }
}

#[test]
fn one_device_is_not_several() {
    for (language, texts) in [
        (
            Language::En,
            ["0 devices", "1 device", "2 devices", "573 devices"],
        ),
        (
            Language::De,
            ["0 Geräte", "1 Gerät", "2 Geräte", "573 Geräte"],
        ),
    ] {
        let _language = speak(language);
        let counts = [0_usize, 1, 2, 573].map(|count| fl!("devices-count", count = count));
        assert_eq!(counts, texts);
        assert!(fl!("keys-count", count = 1_usize, most = 18_usize).starts_with("1 "));
    }
}

/// The names of the keys on the keyboard, wherever a text mentions them.
#[test]
fn shortcuts_have_the_names_that_are_on_the_keyboard() {
    let german = ["Strg", "Umschalt", "Entf", "Bild", "Pos1", "Pfeil"];
    // “Alt+Arrows” in a list of shortcuts, “Alt+arrow keys” in a sentence.
    let english = ["Ctrl", "Shift", "Delete", "Page Up", "Home", "rrow"];
    let (en, de) = (Messages::read("en"), Messages::read("de"));
    let mut found = BTreeSet::new();
    for (en, de) in en.0.iter().zip(&de.0) {
        let is_hint = |text: &String| text.contains('+') || text.contains("Entf");
        if !de.texts.iter().any(is_hint) || de.name == "key-none" {
            continue;
        }
        for (en, de) in en.texts.iter().zip(&de.texts) {
            for (german, english) in german.iter().zip(english) {
                assert_eq!(de.contains(german), en.contains(english), "{en}");
                assert!(!en.contains(german), "{en}");
                if de.contains(german) {
                    found.insert(english);
                }
            }
        }
    }
    assert_eq!(found.len(), english.len(), "{found:?}");
}
