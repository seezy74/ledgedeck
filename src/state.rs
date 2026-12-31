use std::time::Duration;

use crate::audio::{DeviceCmd, Output};
use crate::config::{Action, Config, ConfigError};
use crate::discord::{DiscordCmd, DiscordState};
use crate::hass::{EntityState, HassCmd};
use crate::media::{MediaCmd, MediaState};

/// Messages towards the user interface.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Config(Result<Config, ConfigError>),
    Discord(DiscordState),
    /// `None` while there is no player.
    Media(Option<MediaState>),
    /// The default output, `None` without one.
    Volume(Option<Output>),
    /// Whenever this becomes `Online`, every configured entity has been
    /// reported just before. With anything else, all of them count as unknown.
    HassLink(Link),
    /// Right after `HassLink(NeedsLogin)`, unless Home Assistant has rejected the
    /// token.
    HassNoLogin(NoLogin),
    /// Comes again unchanged if a command has failed. The order is that of
    /// [`hass::entities`](crate::hass::entities).
    Entity(EntityState),
    /// The integration has been asked for a fresh report. From here on it says
    /// nothing that it only knew before.
    Anew(Integration),
    ActionFailed {
        revision: u64,
        page: usize,
        key: usize,
    },
}

/// How old a key press or a media command may be when its turn comes. Waiting
/// for the active monitor takes up to 1.5 seconds; whatever is older has waited
/// behind something that hangs, and nobody expects it any more.
pub const LATE: Duration = Duration::from_secs(2);

/// Messages towards the integrations.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run(KeyAction),
    Discord(DiscordCmd),
    Media(MediaCmd),
    Volume(DeviceCmd),
    Hass(HassCmd),
}

/// A key of the pages has been pressed.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyAction {
    /// Which set of pages `page` and `key` point into.
    pub revision: u64,
    pub page: usize,
    pub key: usize,
    pub action: Action,
}

/// Those whose states go stale if nobody looks after them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    Discord,
    Hass,
}

/// Why there is no token for Home Assistant that could be tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoLogin {
    Missing,
    /// It was entered for another address than the configured one.
    OtherAddress,
}

/// How an integration stands with its service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Offline,
    Connecting,
    Online,
    /// Stays like this until the user signs in again.
    NeedsLogin,
}
