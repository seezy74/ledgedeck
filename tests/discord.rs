//! The Discord integration against a rebuilt socket, token endpoint and keyring.

#[path = "discord/client.rs"]
mod client;
mod common;
#[path = "discord/guard.rs"]
mod guard;
#[path = "discord/login.rs"]
mod login;
#[path = "discord/setup.rs"]
mod setup;
#[path = "discord/window.rs"]
mod window;
