//! How a guided login talks to the user: in the terminal, or in the settings
//! window. The logins themselves know neither.

use std::fs::{File, TryLockError};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use tokio::time::{Instant, sleep};

use crate::config::SessionBackup;
use crate::fl;
use crate::secrets::{Secret, Store};

/// Why a login has ended that the user did not want any more.
pub fn aborted() -> String {
    fl!("login-aborted")
}

/// How long somebody else may take to store a login.
const TURN: Duration = Duration::from_secs(10);

/// What the user has to do somewhere else first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guide {
    /// Wrapped for the terminal: a title, paragraphs and numbered steps.
    pub text: String,
    /// The page that the first step is about, if its address is known.
    pub page: Option<String>,
    /// Part of the text that has to be entered there exactly like this.
    pub copy: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub name: String,
    /// What helps to find the answer: the whole question in the terminal, a
    /// sentence below it in the window.
    pub hint: Option<String>,
    /// Counts if the answer is empty.
    pub default: Option<String>,
}

/// An error of any of these ends the login. The futures can be dropped at any
/// time, and that ends it as well.
pub trait Dialogue: Send {
    /// Returns once the user has seen it.
    fn explain(&mut self, guide: &Guide) -> impl Future<Output = anyhow::Result<()>> + Send;

    fn ask(&mut self, question: &Question) -> impl Future<Output = anyhow::Result<String>> + Send;

    /// Asks for something that must not be seen by anybody. `None` if the user
    /// would like to answer the question before this one again.
    fn ask_secret(
        &mut self,
        name: &str,
    ) -> impl Future<Output = anyhow::Result<Option<Secret>>> + Send;

    /// Says why the last answer does not do. The question comes again.
    fn refuse(&mut self, reason: &str) -> anyhow::Result<()>;

    /// The last secret was tried where it belongs, and it is wrong. After any other
    /// error it may still be right.
    fn reject_secret(&mut self) {}

    /// Says what is going on until the next message.
    fn wait(&mut self, message: &str) -> anyhow::Result<()>;

    /// Everything is checked. From here on the login is stored, and the user can
    /// no longer cancel it.
    fn store(&mut self) -> anyhow::Result<()>;

    fn finish(&mut self, message: &str) -> anyhow::Result<()>;

    /// That of the session this login is a part of, if it is one of several changes.
    fn session_backup(&self) -> Option<SessionBackup> {
        None
    }

    /// The one of the two that is right in this place, such as for what to do
    /// next.
    fn wording<T>(&self, terminal: T, window: T) -> T;
}

/// Reads lines and prints everything as it comes.
pub struct Terminal<I, O, H> {
    input: I,
    output: O,
    read_hidden: H,
}

impl<I, O, H> Terminal<I, O, H> {
    /// `read_hidden` reads a line that must not appear on the screen, and ends the
    /// line there.
    pub fn new(input: I, output: O, read_hidden: H) -> Self {
        Self {
            input,
            output,
            read_hidden,
        }
    }
}

impl<I, O, H> Dialogue for Terminal<I, O, H>
where
    I: BufRead + Send,
    O: Write + Send,
    H: FnMut() -> io::Result<String> + Send,
{
    async fn explain(&mut self, guide: &Guide) -> anyhow::Result<()> {
        writeln!(self.output, "{}", guide.text)?;
        Ok(())
    }

    async fn ask(&mut self, question: &Question) -> anyhow::Result<String> {
        let Question {
            name,
            hint,
            default,
        } = question;
        let prompt = match (default, hint) {
            (Some(default), _) => fl!("login-question-default", name = name, default = default),
            (None, Some(hint)) => hint.clone(),
            (None, None) => fl!("login-question", name = name),
        };
        write!(self.output, "{prompt} ")?;
        self.output.flush()?;
        let mut line = String::new();
        if self.input.read_line(&mut line)? == 0 {
            bail!(aborted());
        }
        Ok(line)
    }

    async fn ask_secret(&mut self, name: &str) -> anyhow::Result<Option<Secret>> {
        write!(
            self.output,
            "{} ",
            fl!("login-question-hidden", name = name)
        )?;
        self.output.flush()?;
        let line = match (self.read_hidden)() {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => bail!(aborted()),
            line => line.with_context(|| fl!("login-no-hidden-input"))?,
        };
        Ok(Some(Secret::new(line)))
    }

    fn refuse(&mut self, reason: &str) -> anyhow::Result<()> {
        writeln!(self.output, "{reason}")?;
        Ok(())
    }

    fn wait(&mut self, message: &str) -> anyhow::Result<()> {
        writeln!(self.output, "{message}")?;
        Ok(())
    }

    fn store(&mut self) -> anyhow::Result<()> {
        Ok(())
    }

    fn finish(&mut self, message: &str) -> anyhow::Result<()> {
        writeln!(self.output, "{message}")?;
        Ok(())
    }

    fn wording<T>(&self, terminal: T, _window: T) -> T {
        terminal
    }
}

/// Stores a login that has proved itself. `enter` writes into the configuration
/// what belongs to the secret. Either both are stored or, if that fails, the
/// keyring has what it had before. If that fails as well, the error says both.
///
/// Another login may be running, in the window or in a terminal. They take turns
/// here, so that the secret of one never meets the configuration of the other.
pub async fn store_login<S: Store>(
    dialogue: &mut impl Dialogue,
    store: &S,
    kind: &str,
    secret: Secret,
    config: &Path,
    enter: impl FnOnce(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let _turn = take_turn(config).await?;
    // This may ask for the password of the keyring, so it can still be cancelled.
    let previous = store.get(kind).await?;
    dialogue.store()?;
    store.set(kind, secret).await?;
    let Err(error) = enter(config) else {
        return Ok(());
    };
    let had_one = previous.is_some();
    let undone = match previous {
        Some(previous) => store.set(kind, previous).await,
        None => store.delete(kind).await,
    };
    let Err(second) = undone else {
        return Err(error);
    };
    let (error, second) = (format!("{error:#}"), format!("{second:#}"));
    Err(anyhow!(if had_one {
        fl!("login-old-not-restored", error = error, second = second)
    } else {
        fl!("login-new-not-removed", error = error, second = second)
    }))
}

/// Until the result is dropped, nobody else stores a login for this
/// configuration. The directory is locked, as the file is replaced by writing.
async fn take_turn(config: &Path) -> anyhow::Result<Option<File>> {
    let directory = match config.parent() {
        Some(parent) if parent != Path::new("") => parent,
        _ => Path::new("."),
    };
    let directory = File::open(directory).with_context(|| {
        let path = directory.display().to_string();
        fl!("login-directory-not-opened", path = path)
    })?;
    let end = Instant::now() + TURN;
    loop {
        match directory.try_lock() {
            Ok(()) => return Ok(Some(directory)),
            // Not every file system can do that.
            Err(TryLockError::Error(_)) => return Ok(None),
            Err(TryLockError::WouldBlock) if Instant::now() >= end => {
                bail!(fl!("login-other-is-stored"))
            }
            Err(TryLockError::WouldBlock) => sleep(Duration::from_millis(20)).await,
        }
    }
}
