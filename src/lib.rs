pub mod actions;
pub mod audio;
pub mod backend;
pub mod backoff;
pub mod config;
pub mod dialogue;
pub mod discord;
pub mod hass;
pub mod hypr;
pub mod i18n;
pub mod media;
pub mod pulse;
pub mod secrets;
pub mod settings;
pub mod state;
pub mod ui;

/// How the deck ends when it fails. Not 1, which is how GTK ends it when the
/// compositor is gone: the service takes that for the end of the session and not
/// for a failure.
pub const DECK_FAILED: u8 = 3;
