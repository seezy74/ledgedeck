//! No German may be left in the code: all of it belongs into `i18n/de`.

use std::collections::BTreeSet;

use crate::literals::now;
use crate::messages::{Messages, SLOT};

/// A value in the text becomes a [`SLOT`].
fn with_slots(text: &str) -> String {
    let mut slotted = String::new();
    let mut rest = text;
    while let Some((start, after)) = rest.split_once('{') {
        slotted.push_str(start);
        slotted.push(SLOT);
        rest = after.split_once('}').map_or("", |(_, rest)| rest);
    }
    slotted + rest
}

/// Words that are in German texts only, but mean no German in the code: the
/// variable `LANG`, and a class of the style sheet.
const NO_GERMAN: &[&str] = &["lang", "symbol"];

#[test]
fn no_german_is_left_in_the_code() {
    let all_words = |language: &str| -> BTreeSet<String> {
        let messages = Messages::read(language).0;
        let texts = messages.iter().flat_map(|message| &message.texts);
        texts.flat_map(|text| words(text)).collect()
    };
    let (german, english) = (all_words("de"), all_words("en"));
    let (de, en) = (Messages::read("de"), Messages::read("en"));
    let german_only: BTreeSet<&str> =
        de.0.iter()
            .flat_map(|message| &message.texts)
            .filter(|text| !en.have(text))
            .map(String::as_str)
            .collect();
    let mut left = Vec::new();
    for (file, text) in now("src") {
        let text = with_slots(&text);
        // “An” is an English word as well, but not here.
        let translated = german_only.contains(text.trim());
        let is_german = |word: &String| {
            let only_german = german.contains(word) && !english.contains(word);
            only_german && !NO_GERMAN.contains(&word.as_str())
        };
        let has_sign = text.contains(['ä', 'ö', 'ü', 'Ä', 'Ö', 'Ü', 'ß', '„']);
        if has_sign || translated || words(&text).iter().any(is_german) {
            left.push(format!("{file}: {text:?}"));
        }
    }
    assert!(left.is_empty(), "{}", left.join("\n"));
}

fn words(text: &str) -> Vec<String> {
    text.split(|char: char| !char.is_alphanumeric() && !"_-./".contains(char))
        .map(|word| word.trim_matches(['.', '-', '/']).to_lowercase())
        .filter(|word| word.contains(char::is_alphabetic))
        .collect()
}
