//! Reading, checking and watching `config.toml`.

mod edit;
mod merge;
mod read;
mod watch;

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;

use crate::fl;
use crate::i18n::{Language, language};

pub use edit::{
    Applied, ApplyError, Backup, SessionBackup, apply, create, has_backup, restore, restore_backup,
    set_discord_client_id, set_home_url, validate,
};
pub use merge::merge;
pub use read::{MAX_KEYS, MAX_NAME, parse};
pub use watch::watch;

/// The layout written for users who have no configuration yet. Both languages
/// differ only in names and comments.
pub const fn default_text(language: Language) -> &'static str {
    match language {
        Language::En => include_str!("../data/config.default.en.toml"),
        Language::De => include_str!("../data/config.default.de.toml"),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub pages: Vec<Page>,
    pub discord_client_id: Option<String>,
    pub home: Option<Home>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub name: String,
    pub keys: Vec<Key>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub label: String,
    /// A freedesktop icon name, the absolute path of a picture, or one or two
    /// characters.
    pub icon: String,
    /// The key has to be held instead of tapped.
    pub hold: bool,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Launch {
        command: Vec<String>,
    },
    Run {
        command: Vec<String>,
    },
    Workspace {
        name: String,
    },
    HideDeck,
    /// Opens the settings window.
    Settings,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Home {
    /// Checked by [`websocket_url`](crate::hass::protocol::websocket_url).
    /// `None` until Home Assistant has been set up.
    pub url: Option<String>,
    /// The IDs in the order of the deck, each of them once.
    pub entities: Vec<String>,
    /// What the deck calls an entity instead of the name from Home Assistant.
    /// Names of others wait until those are chosen.
    pub names: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigError {
    /// 1-based.
    pub line: Option<usize>,
    pub reason: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => f.write_str(&fl!("config-line", line = line, reason = &self.reason)),
            None => f.write_str(&self.reason),
        }
    }
}

impl std::error::Error for ConfigError {}

fn read_error(error: &io::Error) -> ConfigError {
    ConfigError {
        line: None,
        reason: if error.kind() == io::ErrorKind::InvalidData {
            fl!("config-not-text")
        } else {
            fl!("config-unreadable", error = error.to_string())
        },
    }
}

/// `$XDG_CONFIG_HOME/ledgedeck/config.toml`, falling back to `~/.config`.
pub fn default_path(xdg_config_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let base = xdg_config_home
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(".config")))?;
    Some(base.join("ledgedeck/config.toml"))
}

/// Loads the file, first creating it from [`default_text`] if it does not exist.
pub fn load_or_create(path: &Path) -> anyhow::Result<Result<Config, ConfigError>> {
    create_default(path)
        .with_context(|| fl!("config-not-created", path = path.display().to_string()))?;
    Ok(match fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(error) => Err(read_error(&error)),
    })
}

/// `None` without a file, such as for the moment in which an editor replaces it.
pub fn read(path: &Path) -> Option<Result<Config, ConfigError>> {
    match fs::read_to_string(path) {
        Ok(text) => Some(parse(&text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => Some(Err(read_error(&error))),
    }
}

fn create_default(path: &Path) -> io::Result<()> {
    if path.try_exists()? {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // `create_new` keeps a file that appeared in the meantime.
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(default_text(language()).as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_path_prefers_an_absolute_xdg_directory() {
        let path = |xdg: Option<&str>| {
            default_path(xdg.map(PathBuf::from), Some(PathBuf::from("/home/u")))
        };
        assert_eq!(path(Some("/x")), Some("/x/ledgedeck/config.toml".into()));
        let fallback = Some("/home/u/.config/ledgedeck/config.toml".into());
        assert_eq!(path(Some("relative")), fallback);
        assert_eq!(path(None), fallback);
        assert_eq!(default_path(None, None), None);
    }
}
