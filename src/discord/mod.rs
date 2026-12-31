//! Microphone and sound of the running Discord, through its local socket.

pub mod auth;
pub mod client;
pub mod frame;
pub mod guard;
pub mod rpc;
pub mod setup;

use tokio::time::Instant;

use crate::state::Link;

/// What Discord has confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voice {
    /// Keeps its value while `deaf` is set.
    pub mute: bool,
    pub deaf: bool,
}

impl Voice {
    /// Nobody can hear the microphone.
    pub fn mic_silent(self) -> bool {
        self.mute || self.deaf
    }
}

/// Some of the voice settings: a change to ask for, or what an incomplete
/// message contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoicePatch {
    pub mute: Option<bool>,
    pub deaf: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscordCmd {
    /// `seen` is the confirmed state the user wants to change. If it is no
    /// longer the current one, the command does nothing.
    ToggleMic {
        seen: Voice,
    },
    ToggleDeaf {
        seen: Voice,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscordState {
    pub link: Link,
    /// The last confirmed state, `Some` exactly while `link` is `Online`. With
    /// `pending` or `error` set, Discord may already have changed it.
    pub voice: Option<Voice>,
    /// A change has been sent and is not confirmed yet.
    pub pending: bool,
    /// A change was not confirmed in time. Lasts until the next confirmed state.
    pub error: bool,
}

impl DiscordState {
    /// For everything but a working connection.
    pub fn unknown(link: Link) -> Self {
        Self {
            link,
            voice: None,
            pending: false,
            error: false,
        }
    }
}

/// Messages to the integration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// With the moment of the tap.
    Command(DiscordCmd, Instant),
    /// Forget what is known, ask Discord and report again.
    Refresh,
    /// The application ID from the configuration, whether it has changed or not.
    Configured(Option<String>),
    /// `ledgedeck setup discord` has stored new tokens for this application.
    NewLogin(String),
}

/// While deafened, the microphone button brings back both, as in Discord.
pub fn toggle_mic(v: Voice) -> VoicePatch {
    if v.deaf {
        VoicePatch {
            mute: Some(false),
            deaf: Some(false),
        }
    } else {
        VoicePatch {
            mute: Some(!v.mute),
            deaf: None,
        }
    }
}

pub fn toggle_deaf(v: Voice) -> VoicePatch {
    VoicePatch {
        mute: None,
        deaf: Some(!v.deaf),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_in_all_four_states() {
        for (mute, deaf, mic, sound) in [
            (false, false, (Some(true), None), (None, Some(true))),
            (true, false, (Some(false), None), (None, Some(true))),
            (false, true, (Some(false), Some(false)), (None, Some(false))),
            (true, true, (Some(false), Some(false)), (None, Some(false))),
        ] {
            let voice = Voice { mute, deaf };
            let patch = |(mute, deaf)| VoicePatch { mute, deaf };
            assert_eq!(toggle_mic(voice), patch(mic), "{voice:?}");
            assert_eq!(toggle_deaf(voice), patch(sound), "{voice:?}");
            assert_eq!(voice.mic_silent(), mute || deaf);
        }
    }
}
