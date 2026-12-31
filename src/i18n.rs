//! The language of everything people read. The texts are in `i18n/`, built into
//! the program, and [`fl!`](crate::fl) checks their names and arguments against
//! the English ones.

use std::cell::Cell;
use std::env;
use std::marker::PhantomData;
use std::sync::{LazyLock, OnceLock};

use i18n_embed::LanguageLoader;
use i18n_embed::fluent::FluentLanguageLoader;
use i18n_embed::unic_langid::LanguageIdentifier;
use rust_embed::RustEmbed;

#[doc(hidden)]
pub use i18n_embed_fl;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    De,
}

/// The text with this name in the language of the program, as a `String`:
/// `fl!("name", argument = value)`. Values are inserted as they are.
#[macro_export]
macro_rules! fl {
    ($name:literal $(, $argument:ident = $value:expr)* $(,)?) => {
        $crate::i18n::i18n_embed_fl::fl!($crate::i18n::loader(), $name $(, $argument = ($value))*)
    };
}

/// Set once by [`init`]. A program that does not call it speaks English.
static CHOSEN: OnceLock<Language> = OnceLock::new();

thread_local! {
    static SPOKEN: Cell<Option<Language>> = const { Cell::new(None) };
}

/// Chooses the language by the environment. To be called once, before any text
/// is produced.
pub fn init() {
    CHOSEN.get_or_init(|| choose(|name| env::var(name).ok()));
}

pub fn language() -> Language {
    let chosen = || CHOSEN.get().copied().unwrap_or(Language::En);
    SPOKEN.get().unwrap_or_else(chosen)
}

/// The language that these environment variables ask for, as GTK and everything
/// else that uses gettext understands them: German if there is German, otherwise
/// English.
pub fn choose(vars: impl Fn(&str) -> Option<String>) -> Language {
    let var = |name| vars(name).filter(|value| !value.is_empty());
    let mut locales = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter();
    let Some(locale) = locales.find_map(var) else {
        return Language::En;
    };
    // Whoever asks for no language at all does not get one from the list either.
    if matches!(locale.split('.').next(), Some("C" | "POSIX")) {
        return Language::En;
    }
    let list = var("LANGUAGE").unwrap_or(locale);
    list.split(':').find_map(known).unwrap_or(Language::En)
}

/// The language of a locale such as `de_AT.UTF-8`, if there are texts in it.
fn known(locale: &str) -> Option<Language> {
    let code = locale.split(['_', '-', '.', '@']).next()?;
    match code.to_ascii_lowercase().as_str() {
        "de" => Some(Language::De),
        "en" => Some(Language::En),
        _ => None,
    }
}

#[derive(RustEmbed)]
#[folder = "i18n/"]
struct Files;

/// For [`fl!`](crate::fl).
#[doc(hidden)]
pub fn loader() -> &'static FluentLanguageLoader {
    static ENGLISH: LazyLock<FluentLanguageLoader> = LazyLock::new(|| load("en"));
    static GERMAN: LazyLock<FluentLanguageLoader> = LazyLock::new(|| load("de"));
    match language() {
        Language::En => &ENGLISH,
        Language::De => &GERMAN,
    }
}

fn load(language: &str) -> FluentLanguageLoader {
    let id = |code: &str| -> LanguageIdentifier { code.parse().expect("a language code") };
    let loader = FluentLanguageLoader::new(env!("CARGO_PKG_NAME"), id("en"));
    loader
        .load_languages(&Files, &[id(language)])
        .expect("the texts are part of the program");
    // Otherwise every value would be surrounded by invisible signs. Terminals and
    // whoever copies a text would get them as well.
    loader.set_use_isolating(false);
    loader
}

/// A number as it is written in the language of the texts.
pub fn decimal(value: f64, places: usize) -> String {
    written(&format!("{value:.places$}"))
}

/// A number with a percent sign. Most languages have a space between them, and
/// that is up to where it stands.
pub(crate) fn percent(number: &str, space: char) -> String {
    match language() {
        Language::En => format!("{number}%"),
        Language::De => format!("{number}{space}%"),
    }
}

/// The same as [`decimal`] for digits with a point. Without a minus sign in front of nothing.
pub(crate) fn written(number: &str) -> String {
    let unsigned = number.trim_start_matches('-');
    let is_zero = unsigned.bytes().all(|byte| matches!(byte, b'0' | b'.'));
    let number = if is_zero { unsigned } else { number };
    match language() {
        Language::En => number.to_owned(),
        Language::De => number.replace('.', ","),
    }
}

/// Lets this thread have a language of its own until the result is dropped. For
/// tests, which run side by side in one process.
#[doc(hidden)]
pub fn speak(language: Language) -> Speaking {
    Speaking {
        before: SPOKEN.replace(Some(language)),
        thread: PhantomData,
    }
}

#[doc(hidden)]
#[must_use = "it ends when this is dropped"]
pub struct Speaking {
    before: Option<Language>,
    /// Belongs to the thread it was made on.
    thread: PhantomData<*const ()>,
}

impl Drop for Speaking {
    fn drop(&mut self) {
        SPOKEN.set(self.before);
    }
}
