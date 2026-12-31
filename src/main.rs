mod cli;

use std::env;
use std::io::{self, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use ledgedeck::DECK_FAILED;
use ledgedeck::backend::Backend;
use ledgedeck::config::{self, ConfigError};
use ledgedeck::dialogue::{Dialogue, Terminal};
use ledgedeck::discord::auth::TokenEndpoint;
use ledgedeck::discord::client::Services;
use ledgedeck::discord::{guard, setup};
use ledgedeck::fl;
use ledgedeck::hass;
use ledgedeck::i18n;
use ledgedeck::secrets::Keyring;
use ledgedeck::settings;
use ledgedeck::ui;
use tokio::runtime;

use cli::{Ha, Setup, Task};

fn main() -> ExitCode {
    // Before anything can be said.
    i18n::init();
    if let Err(error) = forbid_core_dumps() {
        eprintln!("{}", fl!("core-dumps-stay-on", error = error.to_string()));
    }
    let task = cli::parse().task;
    let failed = match task {
        None => ExitCode::from(DECK_FAILED),
        Some(_) => ExitCode::FAILURE,
    };
    let result = match task {
        None => start(),
        Some(Task::Toggle) => ui::toggle(),
        Some(Task::Settings) => open_settings(),
        Some(Task::Setup(Setup::Discord)) => setup_discord(),
        Some(Task::Setup(Setup::HomeAssistant)) => setup_home_assistant(),
        Some(Task::Ha(Ha::List)) => list_home_assistant(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", fl!("error", reason = format!("{error:#}")));
            failed
        }
    }
}

/// The tokens for Discord and Home Assistant are in the memory. Only the soft
/// limit, as in `ledgedeck.service`: a program that the deck starts may raise it
/// again.
fn forbid_core_dumps() -> io::Result<()> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both only get a pointer to a value that outlives the call.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_CORE, &raw mut limit) != 0 {
            return Err(io::Error::last_os_error());
        }
        limit.rlim_cur = 0;
        if libc::setrlimit(libc::RLIMIT_CORE, &raw const limit) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn log_to_stderr() {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .init();
}

fn start() -> anyhow::Result<()> {
    log_to_stderr();
    let Some(app) = ui::claim()? else {
        println!("{}", fl!("already-running"));
        return Ok(());
    };

    let path = config_path()?;
    let config = config::load_or_create(&path).unwrap_or_else(|error| {
        Err(ConfigError {
            line: None,
            reason: format!("{error:#}"),
        })
    });

    let (sender, events) = async_channel::unbounded();
    let _watch = config::watch(path.clone(), sender.clone()).inspect_err(|error| {
        let error = format!("{error:#}");
        tracing::warn!("{}", fl!("config-changes-unseen", error = error));
    });
    let voice_file = guard::default_path(var("XDG_STATE_HOME"), var("HOME"))
        .with_context(|| fl!("no-state-directory"))?;
    let backend = Backend::start(sender, runtime_dir()?, voice_file)
        .with_context(|| fl!("backend-not-starting"))?;
    ui::run(&app, config, events, backend, colours_beside(&path))
}

fn open_settings() -> anyhow::Result<()> {
    log_to_stderr();
    let path = config_path()?;
    let colours = colours_beside(&path);
    settings::run(path, colours)
}

fn setup_discord() -> anyhow::Result<()> {
    let path = config_path()?;
    let services = Services {
        runtime_dir: runtime_dir()?,
        store: Keyring::interactive(),
        endpoint: TokenEndpoint::discord(),
    };
    let mut terminal = terminal();
    let setup = setup::run(&services, &path, &mut terminal);
    let client_id = runtime()?.block_on(setup)?;
    println!("{}", ui::about_login(ui::discord_login(&client_id)));
    Ok(())
}

fn setup_home_assistant() -> anyhow::Result<()> {
    let path = config_path()?;
    let keyring = Keyring::interactive();
    let mut terminal = terminal();
    let setup = hass::setup::run(&keyring, &path, &mut terminal);
    let url = runtime()?.block_on(setup)?;
    println!("{}", ui::about_login(ui::home_assistant_login(&url)));
    Ok(())
}

fn terminal() -> impl Dialogue {
    let input = BufReader::new(io::stdin());
    Terminal::new(input, io::stdout(), rpassword::read_password)
}

fn list_home_assistant() -> anyhow::Result<()> {
    let config =
        config::load_or_create(&config_path()?)?.with_context(|| fl!("config-is-invalid"))?;
    let keyring = Keyring::interactive();
    let list = hass::list::run(&keyring, config.home.as_ref());
    let table = runtime()?.block_on(list)?;
    show(&table, &mut io::stdout().lock())?;
    Ok(())
}

fn show(table: &str, output: &mut impl Write) -> io::Result<()> {
    let written = output
        .write_all(table.as_bytes())
        .and_then(|()| output.flush());
    match written {
        // Whoever has closed the pager has seen enough.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => written,
    }
}

fn runtime() -> io::Result<runtime::Runtime> {
    runtime::Builder::new_current_thread().enable_all().build()
}

fn var(name: &str) -> Option<PathBuf> {
    env::var_os(name).map(PathBuf::from)
}

fn config_path() -> anyhow::Result<PathBuf> {
    config::default_path(var("XDG_CONFIG_HOME"), var("HOME"))
        .with_context(|| fl!("no-config-directory"))
}

fn runtime_dir() -> anyhow::Result<PathBuf> {
    let name = "XDG_RUNTIME_DIR";
    var(name).with_context(|| fl!("variable-not-set", name = name))
}

/// Noctalia writes its colours for GTK into the directory that also contains
/// `ledgedeck/config.toml`.
fn colours_beside(config: &Path) -> PathBuf {
    let base = config.ancestors().nth(2).unwrap_or(config);
    base.join("gtk-4.0/noctalia.css")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breaks after some bytes, or only once everything is flushed.
    struct Pager {
        room: usize,
        error: io::ErrorKind,
    }

    impl Write for Pager {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let count = bytes.len().min(self.room);
            self.room -= count;
            if count == 0 {
                Err(self.error.into())
            } else {
                Ok(count)
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(self.error.into())
        }
    }

    #[test]
    fn closing_the_pager_is_no_error_but_a_full_disk_is() {
        for room in [0, 3, 100] {
            let show_to = |error| show("a long table", &mut Pager { room, error });
            assert!(show_to(io::ErrorKind::BrokenPipe).is_ok(), "{room}");
            assert!(show_to(io::ErrorKind::StorageFull).is_err(), "{room}");
        }
    }
}
