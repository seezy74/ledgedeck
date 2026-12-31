//! Changes to an existing `config.toml`, by the setup and by the settings.
//!
//! Only what is different between two configurations is written. All other keys,
//! pages and sections keep their exact text, wherever they move, and comments
//! stay with what they belong to ([`layout`] says to what).
//!
//! An entry of the new configuration continues the old one with the same
//! content, on its own page first; then one that is mostly the same; then the
//! one in the same place. If two have changed places, the comments between them
//! that belong to neither stay above both. Separate lists of devices become
//! `entities` once the devices themselves change, and not before.

mod entry;
mod home;
mod layout;
mod list;
mod pages;
mod pair;

use std::fmt;
use std::fs::{self, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, fchown};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context;
use tempfile::NamedTempFile;
use toml_edit::TomlError;

use self::layout::Layout;
pub(super) use self::pages::Plan;
use super::{Config, ConfigError, default_text, parse};

use crate::fl;
use crate::i18n::language;

const BYTE_ORDER_MARK: char = '\u{feff}';

/// Whether to keep the previous content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backup {
    /// In a file of the same name with `.bak` at the end, next to the real file
    /// if the path is a symbolic link. It replaces an older one.
    First,
    None,
}

/// Whether the backup of this session exists: what the file had before any of its
/// changes. The settings window shares it with the logins in it, which write into
/// the file themselves.
#[derive(Debug, Clone, Default)]
pub struct SessionBackup(Arc<AtomicBool>);

impl SessionBackup {
    /// What the next change has to do.
    pub fn next(&self) -> Backup {
        if self.0.load(Ordering::Relaxed) {
            Backup::None
        } else {
            Backup::First
        }
    }

    pub fn made(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug)]
pub enum ApplyError {
    /// The file does not contain `before` any more.
    Changed,
    /// The new configuration would not be valid. The error has no line, as the
    /// text does not exist anywhere.
    Invalid(ConfigError),
    Io(io::Error),
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed => f.write_str(&fl!("config-changed")),
            Self::Invalid(error) => error.fmt(f),
            Self::Io(error) => f.write_str(&fl!("config-no-access", error = error.to_string())),
        }
    }
}

impl std::error::Error for ApplyError {}

impl From<io::Error> for ApplyError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// A change that has been written.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub config: Config,
    /// The whole file before and after it, for [`restore`].
    pub before: String,
    pub after: String,
}

/// Turns the file from `before` into `after`. A reader sees either the old or
/// the new content. After an error the file is as it was.
pub fn apply(
    path: &Path,
    before: &Config,
    after: &Config,
    backup: Backup,
) -> Result<Applied, ApplyError> {
    // Renaming would replace a symbolic link instead of the file behind it.
    let path = fs::canonicalize(path)?;
    let text = fs::read_to_string(&path)?;
    if parse(&text).as_ref() != Ok(before) {
        return Err(ApplyError::Changed);
    }
    let new = if before == after {
        text.clone()
    } else {
        rewrite(&text, before, after).map_err(|error| {
            tracing::error!(
                "{}",
                fl!("config-change-invalid", error = error.to_string())
            );
            ApplyError::Invalid(error)
        })?
    };
    write(&path, &text, &new, backup, || ())?;
    Ok(Applied {
        config: after.clone(),
        before: text,
        after: new,
    })
}

/// Writes a file that is gone once more, with its last `text` if that is known.
/// Returns the text. One that is there again counts as changed and stays.
pub fn create(path: &Path, config: &Config, text: Option<&str>) -> Result<String, ApplyError> {
    let directory_of = |path: &Path| path.parent().unwrap_or(Path::new(".")).to_owned();
    // The link itself may still be there.
    let path = match fs::read_link(path) {
        Ok(target) => directory_of(path).join(target),
        Err(_) => path.to_owned(),
    };
    let text = match text {
        Some(text) => text.to_owned(),
        // With the explanations of a new file.
        None => {
            let default = default_text(language());
            parse(default)
                .and_then(|before| rewrite(default, &before, config))
                .map_err(ApplyError::Invalid)?
        }
    };
    let directory = directory_of(&path);
    fs::create_dir_all(&directory)?;
    let mut file = tempfile::Builder::new()
        // What the user's umask leaves of it, as for any new file.
        .permissions(Permissions::from_mode(0o666))
        .tempfile_in(directory)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(&path) {
        Ok(_) => Ok(text),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            Err(ApplyError::Changed)
        }
        Err(error) => Err(error.error.into()),
    }
}

/// Turns the exact text `now` of the file into `then`, with every comment.
pub fn restore(path: &Path, now: &str, then: &str, backup: Backup) -> Result<Config, ApplyError> {
    let path = fs::canonicalize(path)?;
    if fs::read(&path)? != now.as_bytes() {
        return Err(ApplyError::Changed);
    }
    let config = parse(then).map_err(|error| {
        ApplyError::Invalid(ConfigError {
            line: None,
            ..error
        })
    })?;
    write(&path, now, then, backup, || ())?;
    Ok(config)
}

/// Everything that takes time comes first. `staged` runs after that; from there
/// on only the comparison and the renaming are left, so that hardly anything can
/// be saved by others without being noticed.
fn write(
    path: &Path,
    now: &str,
    then: &str,
    backup: Backup,
    staged: impl FnOnce(),
) -> Result<(), ApplyError> {
    if now == then {
        return Ok(());
    }
    let old = match backup {
        Backup::First => Some(stage(path, now.as_bytes())?),
        Backup::None => None,
    };
    let new = stage(path, then.as_bytes())?;
    staged();
    if fs::read(path)? != now.as_bytes() {
        return Err(ApplyError::Changed);
    }
    if let Some(old) = old {
        old.persist(backup_of(path)).map_err(io::Error::from)?;
    }
    new.persist(path).map_err(io::Error::from)?;
    Ok(())
}

/// The path has to be that of the real file.
fn backup_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    name.into()
}

/// Whether there is a backup that [`restore_backup`] can use.
pub fn has_backup(path: &Path) -> bool {
    let read = |path| fs::read_to_string(backup_of(path)).ok();
    let text = fs::canonicalize(path).ok().as_deref().and_then(read);
    text.is_some_and(|text| parse(&text).is_ok())
}

/// Puts the backup in the place of a file that is broken. What was in the file
/// becomes the backup, as somebody has worked on it. A file that is valid again
/// stays; it counts as changed.
pub fn restore_backup(path: &Path) -> Result<Config, ApplyError> {
    swap_with_backup(path, || ())
}

/// For `staged` see [`write`].
fn swap_with_backup(path: &Path, staged: impl FnOnce()) -> Result<Config, ApplyError> {
    let path = fs::canonicalize(path)?;
    let now = fs::read(&path)?;
    if str::from_utf8(&now).is_ok_and(|now| parse(now).is_ok()) {
        return Err(ApplyError::Changed);
    }
    let backup = backup_of(&path);
    let text = fs::read_to_string(&backup)?;
    let config = parse(&text).map_err(ApplyError::Invalid)?;
    let old = stage(&path, &now)?;
    let new = stage(&path, text.as_bytes())?;
    staged();
    if fs::read(&path)? != now {
        return Err(ApplyError::Changed);
    }
    // In this order the good text is never missing.
    new.persist(&path).map_err(io::Error::from)?;
    old.persist(&backup).map_err(io::Error::from)?;
    Ok(config)
}

/// A complete file next to `path`, with its owner and its permissions.
fn stage(path: &Path, content: &[u8]) -> io::Result<NamedTempFile> {
    let directory = path.parent().unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(directory)?;
    let model = fs::metadata(path)?;
    // Only root may give a file to anyone; the group alone may still be possible.
    let group = Some(model.gid());
    if fchown(file.as_file(), Some(model.uid()), group).is_err() {
        let _ = fchown(file.as_file(), None, group);
    }
    // After that, as a new owner takes some of the permissions away.
    file.as_file().set_permissions(model.permissions())?;
    file.write_all(content)?;
    file.as_file().sync_all()?;
    Ok(file)
}

/// Checks a configuration that is in no file yet, by the rules of [`parse`]. The
/// error has no line.
pub fn validate(config: &Config) -> Result<(), ConfigError> {
    const SMALLEST: &str = "[[page]]\nname = \"\"\n";
    rewrite(SMALLEST, &parse(SMALLEST)?, config).map(drop)
}

/// Enters the application ID. Without a session there is no backup.
pub fn set_discord_client_id(
    path: &Path,
    client_id: &str,
    session: Option<&SessionBackup>,
) -> anyhow::Result<()> {
    set(path, session, |config| {
        config.discord_client_id = Some(client_id.to_owned());
    })
}

/// Enters the address of Home Assistant. Without a session there is no backup.
pub fn set_home_url(path: &Path, url: &str, session: Option<&SessionBackup>) -> anyhow::Result<()> {
    set(path, session, |config| {
        config.home.get_or_insert_default().url = Some(url.to_owned());
    })
}

fn set(
    path: &Path,
    session: Option<&SessionBackup>,
    change: impl FnOnce(&mut Config),
) -> anyhow::Result<()> {
    let text = fs::read_to_string(path)
        .with_context(|| fl!("config-path-unreadable", path = path.display().to_string()))?;
    let before = parse(&text)?;
    let mut after = before.clone();
    change(&mut after);
    let backup = session.map_or(Backup::None, SessionBackup::next);
    apply(path, &before, &after, backup)?;
    if let Some(session) = session
        && before != after
    {
        session.made();
    }
    Ok(())
}

/// The text with the new configuration, which has been read back.
fn rewrite(text: &str, before: &Config, after: &Config) -> Result<String, ConfigError> {
    let failed = |reason: String| ConfigError { line: None, reason };
    let new = edited(text, before, after).map_err(|_| failed(fl!("config-change-impossible")))?;
    let read = parse(&new).map_err(|error| failed(error.reason))?;
    match difference(&read, after) {
        Some(reason) => Err(failed(reason)),
        None => Ok(new),
    }
}

/// What the text does not say as it was meant, for the user.
fn difference(read: &Config, wanted: &Config) -> Option<String> {
    if read.pages != wanted.pages {
        Some(fl!("config-change-lost-pages"))
    } else if read.discord_client_id != wanted.discord_client_id {
        Some(fl!("config-change-lost-discord"))
    } else if read.home != wanted.home {
        Some(fl!("config-change-lost-home"))
    } else {
        None
    }
}

fn edited(text: &str, before: &Config, after: &Config) -> Result<String, TomlError> {
    let (mark, text) = match text.strip_prefix(BYTE_ORDER_MARK) {
        Some(text) => (Some(BYTE_ORDER_MARK), text),
        None => (None, text),
    };
    // The library turns all line ends into plain ones.
    let has_returns = text.contains("\r\n") && !text.replace("\r\n", "").contains('\n');
    let mut text = if has_returns {
        text.replace("\r\n", "\n")
    } else {
        text.to_owned()
    };
    let is_open = !text.is_empty() && !text.ends_with('\n');
    if is_open {
        text.push('\n');
    }

    let mut layout = Layout::parse(&text)?;
    if before.pages != after.pages {
        pages::edit_pages(&mut layout, &before.pages, &after.pages)?;
    }
    if before.discord_client_id != after.discord_client_id {
        home::edit_discord(&mut layout, after.discord_client_id.as_deref())?;
    }
    if before.home != after.home {
        home::edit_home(&mut layout, before.home.as_ref(), after.home.as_ref())?;
    }

    let mut text = layout.to_string();
    if is_open && text.ends_with('\n') {
        text.pop();
    }
    if has_returns {
        text = text.replace('\n', "\r\n");
    }
    Ok(mark.into_iter().chain(text.chars()).collect())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{chown, symlink};

    use super::*;
    use crate::i18n::Language;

    const DEFAULT: &str = default_text(Language::En);

    fn with(text: &str, change: impl FnOnce(&mut Config)) -> Result<String, ConfigError> {
        let before = parse(text)?;
        let mut after = before.clone();
        change(&mut after);
        rewrite(text, &before, &after)
    }

    fn with_client_id(text: &str, client_id: &str) -> Result<String, ConfigError> {
        with(text, |config| {
            config.discord_client_id = Some(client_id.into())
        })
    }

    fn with_home_url(text: &str, url: &str) -> Result<String, ConfigError> {
        with(text, |config| {
            config.home.get_or_insert_default().url = Some(url.into());
        })
    }

    const PAGE: &str = "[[page]]\nname   =  'P' # Seite\n";

    #[test]
    fn a_new_section_leaves_the_rest_alone() {
        let new = with_client_id(DEFAULT, "42").unwrap();
        assert_eq!(parse(&new).unwrap().discord_client_id.unwrap(), "42");
        let added = "\n[discord]\nclient_id = \"42\"\n";
        assert!(new.contains(added), "{new}");
        assert_eq!(new.replacen(added, "", 1), DEFAULT);
    }

    #[test]
    fn an_existing_id_is_replaced_in_place() {
        let text = format!("[discord] # App\nclient_id   = \"1\" # alt\n\n{PAGE}");
        let expected = text.replace("\"1\"", "\"42\"");
        assert_eq!(with_client_id(&text, "42").unwrap(), expected);
        let windows = |text: &str| text.replace('\n', "\r\n");
        assert_eq!(
            with_client_id(&windows(&text), "42").unwrap(),
            windows(&expected)
        );
        let inline = format!("discord = {{ client_id = \"1\" }}\n{PAGE}");
        let new = with_client_id(&inline, "42").unwrap();
        assert_eq!(new, inline.replace("\"1\"", "\"42\""));
    }

    #[test]
    fn the_address_of_home_assistant_leaves_the_devices_alone() {
        const URL: &str = "http://ha.local:8123";
        let new = with_home_url(DEFAULT, URL).unwrap();
        let added = format!("\n[home]\nurl = \"{URL}\"\n");
        assert_eq!(new.replacen(&added, "", 1), DEFAULT);

        let old = format!(
            "{PAGE}\n[home] # Haus\nlights = [\n  \"light.a\", # Decke\n]\nurl = \"http://alt\" # hier\n\n[discord]\nclient_id = \"1\"\n"
        );
        let expected = old.replace("http://alt", URL);
        assert_eq!(with_home_url(&old, URL).unwrap(), expected);
        assert_eq!(with_home_url(&expected, URL).unwrap(), expected);

        let without = old.replace("url = \"http://alt\" # hier\n", "");
        let new = with_home_url(&without, URL).unwrap();
        assert_eq!(new.replacen(&format!("url = \"{URL}\"\n"), "", 1), without);
        assert!(with_home_url(&old, "http://me:pw@ha").is_err());
    }

    #[test]
    fn the_address_of_home_assistant_leaves_the_names_alone() {
        const URL: &str = "http://ha.local:8123";
        let old = format!(
            "{PAGE}\n[home]\nurl = \"http://alt\"\nlights = [\"light.a\"]\n\n# Namen\n[home.names]\n\"light.a\"  = 'Decke' # oben\n"
        );
        let new = with_home_url(&old, URL).unwrap();
        assert_eq!(new, old.replace("http://alt", URL));
        assert_eq!(parse(&new).unwrap().home.unwrap().names["light.a"], "Decke");

        let without = old.replace("url = \"http://alt\"\n", "");
        let new = with_home_url(&without, URL).unwrap();
        assert_eq!(new.replacen(&format!("url = \"{URL}\"\n"), "", 1), without);
        assert_eq!(parse(&new).unwrap().home.unwrap().names["light.a"], "Decke");
    }

    #[test]
    fn an_invalid_file_is_not_touched() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "[[page]\n").unwrap();
        assert!(set_discord_client_id(&path, "42", None).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[[page]\n");
    }

    /// Whatever another program saves while the new files are being written.
    #[test]
    fn a_save_in_the_last_moment_is_not_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        // Another comment, another order of bytes, or no text at all.
        for other in [&b"# neu\n"[..], b"\xff", b""] {
            for backup in [Backup::First, Backup::None] {
                fs::write(&path, PAGE).unwrap();
                let save = || {
                    // Everything slow has happened by now, but nothing visible.
                    let files = 2 + usize::from(backup == Backup::First);
                    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), files);
                    assert_eq!(fs::read_to_string(&path).unwrap(), PAGE);
                    fs::write(&path, other).unwrap();
                };
                let error = write(&path, PAGE, DEFAULT, backup, save).unwrap_err();
                assert!(matches!(error, ApplyError::Changed), "{error}");
                assert_eq!(fs::read(&path).unwrap(), other);
                assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
            }
        }
    }

    #[test]
    fn a_save_in_the_last_moment_is_not_replaced_by_the_backup() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let backup = backup_of(&path);
        for other in [PAGE.as_bytes(), b"[[page]\n# neu\n", b"\xff", b""] {
            fs::write(&path, "[[page]\n").unwrap();
            fs::write(&backup, DEFAULT).unwrap();
            let save = || {
                assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 4);
                fs::write(&path, other).unwrap();
            };
            let error = swap_with_backup(&path, save).unwrap_err();
            assert!(matches!(error, ApplyError::Changed), "{error}");
            assert_eq!(fs::read(&path).unwrap(), other);
            assert_eq!(fs::read_to_string(&backup).unwrap(), DEFAULT);
            assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
        }
    }

    #[test]
    fn the_group_survives() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, PAGE).unwrap();
        let usual = fs::metadata(&path).unwrap().gid();
        let mut groups = [0; 64];
        // SAFETY: the length is that of the array.
        let count = unsafe { libc::getgroups(64, groups.as_mut_ptr()) };
        let groups = &groups[..usize::try_from(count).unwrap()];
        let can_be_given =
            |&&group: &&u32| group != usual && chown(&path, None, Some(group)).is_ok();
        // Without a second group there is nothing to see.
        let Some(&group) = groups.iter().find(can_be_given) else {
            return;
        };
        write(&path, PAGE, DEFAULT, Backup::First, || ()).unwrap();
        for name in ["config.toml", "config.toml.bak"] {
            let file = fs::metadata(directory.path().join(name)).unwrap();
            assert_eq!(file.gid(), group, "{name}");
        }
    }

    #[test]
    fn permissions_and_links_survive() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("dotfiles.toml");
        let link = directory.path().join("config.toml");
        fs::write(&target, PAGE).unwrap();
        symlink(&target, &link).unwrap();
        for mode in [0o640, 0o600, 0o666] {
            fs::write(&target, PAGE).unwrap();
            fs::set_permissions(&target, fs::Permissions::from_mode(mode)).unwrap();
            set_discord_client_id(&link, "42", None).unwrap();
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            let permissions = fs::metadata(&target).unwrap().permissions();
            assert_eq!(permissions.mode() & 0o777, mode);
            let text = fs::read_to_string(&target).unwrap();
            assert_eq!(parse(&text).unwrap().discord_client_id.unwrap(), "42");
        }
        // No temporary file is left behind.
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    }
}
