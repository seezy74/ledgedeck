//! Asks Home Assistant for its devices, on a thread of its own.

use std::io;
use std::thread;
use std::time::Duration;

use tokio::runtime;
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::config::Home;
use crate::hass::connection;
use crate::hass::list::{self, List};
use crate::secrets::Store;

/// For everything together.
pub const LIMIT: Duration = Duration::from_secs(15);

/// Why there are no devices to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NotSetUp,
    /// The token was entered for another address and is not sent to this one.
    OtherAddress(String),
    /// Nothing may try again by itself: every attempt counts towards a ban.
    TokenRejected,
    Unreachable,
    /// Something else, as a sentence.
    Other(String),
}

impl From<list::Error> for Problem {
    fn from(error: list::Error) -> Self {
        use connection::Error as Connection;
        match error {
            list::Error::NotSetUp => Self::NotSetUp,
            list::Error::OtherAddress(address) => Self::OtherAddress(address),
            list::Error::Address(error) => Self::Other(error.to_string()),
            list::Error::Keyring(error) => Self::Other(format!("{error:#}.")),
            list::Error::Connection(Connection::TokenRejected) => Self::TokenRejected,
            list::Error::Connection(Connection::Unreachable(_) | Connection::NoAnswer) => {
                Self::Unreachable
            }
            list::Error::Connection(error) => Self::Other(format!("{error}.")),
        }
    }
}

/// A question that is being answered. Dropping it ends the connection.
#[derive(Debug)]
pub struct Fetch {
    _alive: oneshot::Sender<()>,
}

/// Begins to ask. The answer does not come if the [`Fetch`] is dropped before.
pub fn fetch<S: Store + 'static>(
    store: S,
    home: Home,
    limit: Duration,
) -> io::Result<(Fetch, oneshot::Receiver<Result<List, Problem>>)> {
    let (alive, dropped) = oneshot::channel::<()>();
    let (sender, answer) = oneshot::channel();
    let runtime = runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    thread::Builder::new()
        .name("home-assistant".into())
        .spawn(move || {
            runtime.block_on(async {
                let list = timeout(limit, list::fetch(&store, &home));
                tokio::select! {
                    _ = dropped => {}
                    list = list => {
                        let list = list.map_or(Err(Problem::Unreachable), |list| {
                            list.map_err(Problem::from)
                        });
                        // Nobody waits for it if the window has just been closed.
                        let _ = sender.send(list);
                    }
                }
            });
            // Looking up a name cannot be interrupted, but nobody waits for it.
            runtime.shutdown_background();
        })?;
    Ok((Fetch { _alive: alive }, answer))
}

/// Decides when the devices have to be loaded.
#[derive(Debug, Default)]
pub struct Asked {
    /// The address that was asked last. `None` before the first time.
    last: Option<Option<String>>,
    /// The address that the window still shows although a login has replaced it.
    /// The new token is none of its business.
    replaced: Option<Option<String>>,
}

impl Asked {
    pub fn ask(&mut self, address: Option<String>) {
        self.last = Some(address);
    }

    /// There is a new token for `address`, and the window shows `shown`. It may see
    /// other devices, or devices at last.
    pub fn log_in(&mut self, address: &str, shown: Option<String>) {
        self.last = None;
        self.replaced = (shown.as_deref() != Some(address)).then_some(shown);
    }

    /// Whether the devices of the address that is shown now are still missing.
    pub fn is_due(&mut self, shown: &Option<String>) -> bool {
        if self.replaced.as_ref() == Some(shown) {
            return false;
        }
        self.replaced = None;
        self.last.as_ref() != Some(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(name: &str) -> Option<String> {
        Some(format!("http://{name}"))
    }

    #[test]
    fn another_address_is_asked_once() {
        let mut asked = Asked::default();
        for shown in [None, address("a"), address("b"), address("a")] {
            assert!(asked.is_due(&shown));
            asked.ask(shown.clone());
            assert!(!asked.is_due(&shown));
        }
    }

    #[test]
    fn after_a_login_the_devices_wait_for_the_new_address() {
        for old in [None, address("alt")] {
            let mut asked = Asked::default();
            asked.ask(old.clone());
            asked.log_in("http://neu", old.clone());
            // The file has not been read again yet.
            assert!(!asked.is_due(&old));
            assert!(!asked.is_due(&old));
            assert!(asked.is_due(&address("neu")));
            asked.ask(address("neu"));
            assert!(!asked.is_due(&address("neu")));
            // From there on as always.
            assert!(asked.is_due(&old));
        }
    }

    /// Then the file stays as it is, and nobody will read it again.
    #[test]
    fn a_new_token_for_the_same_address_is_used_at_once() {
        let mut asked = Asked::default();
        asked.ask(address("a"));
        asked.log_in("http://a", address("a"));
        assert!(asked.is_due(&address("a")));
        asked.ask(address("a"));
        assert!(!asked.is_due(&address("a")));
        // The same if the file was faster than the news of the login.
        asked.ask(address("neu"));
        asked.log_in("http://neu", address("neu"));
        assert!(asked.is_due(&address("neu")));
    }
}
