//! The Home Assistant integration against a rebuilt server and keyring.

#[path = "hass/address.rs"]
mod address;
#[path = "hass/client.rs"]
mod client;
#[path = "common/hass.rs"]
mod fake;
#[path = "hass/list.rs"]
mod list;
#[path = "hass/settings.rs"]
mod settings;
#[path = "hass/setup.rs"]
mod setup;
#[path = "hass/window.rs"]
mod window;
