//! The same login, led by the settings window, and two logins at once.

use std::fs;
use std::future::pending;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_channel::Receiver;
use ledgedeck::config::{SessionBackup, default_text, parse};
use ledgedeck::hass::setup;
use ledgedeck::i18n::{Language, speak};
use ledgedeck::secrets::{Secret, Store};
use ledgedeck::settings::connections::attempt::{Attempt, Remote, Step};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

use crate::fake::{FakeHass, Keys, Peer, TOKEN, disguises, entry};

const DEFAULT: &str = default_text(Language::De);

/// What goes wrong with the keyring.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fault {
    None,
    /// It asks for the password when the previous token is read, and nobody
    /// answers.
    Reading,
    /// It takes the new token, but does nothing after that.
    Undoing,
}

/// Storing takes a while, so that others can come in between.
struct Slow {
    keys: Keys,
    fault: Fault,
    /// How often it has been read and written.
    counts: [AtomicUsize; 2],
}

impl Slow {
    fn count(&self, index: usize) -> usize {
        self.counts[index].fetch_add(1, Ordering::SeqCst) + 1
    }

    fn undo(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.fault != Fault::Undoing, "Schlüsselbund verstummt");
        Ok(())
    }
}

impl Store for Slow {
    async fn get(&self, kind: &str) -> anyhow::Result<Option<Secret>> {
        // The first time is before any question.
        if self.count(0) == 2 && self.fault == Fault::Reading {
            pending::<()>().await;
        }
        self.keys.get(kind).await
    }

    async fn set(&self, kind: &str, value: Secret) -> anyhow::Result<()> {
        if self.count(1) == 2 {
            self.undo()?;
        }
        sleep(Duration::from_millis(30)).await;
        self.keys.set(kind, value).await?;
        sleep(Duration::from_millis(30)).await;
        Ok(())
    }

    async fn delete(&self, kind: &str) -> anyhow::Result<()> {
        self.undo()?;
        self.keys.delete(kind).await
    }
}

const OLD: &str = "http://alt:8123";

struct Desk {
    directory: TempDir,
    keys: Keys,
    fault: Fault,
    backup: SessionBackup,
    language: Language,
}

impl Desk {
    fn new() -> Self {
        let desk = Self {
            directory: tempfile::tempdir().unwrap(),
            keys: Keys::with_token(OLD, TOKEN),
            fault: Fault::None,
            backup: SessionBackup::default(),
            language: Language::De,
        };
        let config = format!("{DEFAULT}\n[home]\nurl = \"{OLD}\"\n");
        fs::write(desk.config(), config).unwrap();
        desk
    }

    fn config(&self) -> PathBuf {
        self.directory.path().join("config.toml")
    }

    fn start(&self) -> (Attempt, Receiver<Step>) {
        let store = Slow {
            keys: self.keys.clone(),
            fault: self.fault,
            counts: Default::default(),
        };
        let config = self.config();
        let (backup, language) = (self.backup.clone(), self.language);
        let login = async move |window: &mut Remote| {
            window.backup = Some(backup);
            // For good: the login has this thread for itself.
            std::mem::forget(speak(language));
            setup::run(&store, &config, window).await
        };
        Attempt::start(login, |_| Ok(false)).unwrap()
    }

    fn login(&self) -> (String, String) {
        let config = parse(&fs::read_to_string(self.config()).unwrap()).unwrap();
        (
            config.home.unwrap().url.unwrap(),
            self.keys.entry().unwrap(),
        )
    }

    fn assert_untouched(&self) {
        assert_eq!(self.login(), (OLD.into(), entry(OLD, TOKEN)));
    }
}

/// `None` once the attempt has ended.
async fn until_end(steps: &Receiver<Step>) -> Option<Step> {
    let step = timeout(Duration::from_secs(10), steps.recv()).await;
    step.expect("still running").ok()
}

async fn next(steps: &Receiver<Step>) -> Step {
    until_end(steps).await.expect("ended")
}

async fn begin(steps: &Receiver<Step>) {
    let Step::Explain(guide, seen) = next(steps).await else {
        panic!("no guide");
    };
    assert_eq!(guide.page.as_deref(), Some("http://alt:8123/profile"));
    seen.send(()).unwrap();
}

async fn enter(steps: &Receiver<Step>, address: &str, token: Option<&str>) {
    let Step::Ask(question, answer) = next(steps).await else {
        panic!("no question");
    };
    assert_eq!(question.default.as_deref(), Some(OLD));
    answer.send(address.into()).unwrap();
    let Step::AskSecret(answer) = next(steps).await else {
        panic!("no question for the token");
    };
    answer.send(token.map(Secret::new)).unwrap();
}

/// Everything that was said until the end, and the result.
async fn rest(steps: &Receiver<Step>) -> (String, Result<String, String>) {
    let mut said = String::new();
    loop {
        let step = next(steps).await;
        said += &format!("{step:?}\n");
        if let Step::Done(result) = step {
            return (said, result);
        }
    }
}

async fn is_closed(peer: &mut Peer) -> bool {
    let closed = timeout(Duration::from_secs(5), peer.is_closed());
    closed.await.unwrap()
}

#[tokio::test]
async fn the_address_can_be_changed_until_the_token_is_there() {
    let desk = Desk::new();
    let hass = FakeHass::start().await;
    let (_attempt, steps) = desk.start();
    begin(&steps).await;
    // The user has noticed a mistake in the address.
    enter(&steps, "http://127.0.0.1:1", None).await;
    enter(&steps, &hass.url(), Some(" token-neu\n")).await;
    let mut peer = hass.accept().await;
    assert_eq!(peer.token().await, "token-neu");
    desk.assert_untouched();
    let before = fs::read_to_string(desk.config()).unwrap();
    peer.accept_token().await;
    let (said, result) = rest(&steps).await;
    let message = result.unwrap();
    assert!(message.contains("2026.1.0"), "{message}");
    assert!(message.contains("Bereich „Home Assistant“"), "{message}");
    assert!(!message.contains("ledgedeck ha list"), "{message}");
    assert!(message.contains("beim nächsten Start"), "{message}");
    // From there on the dialog offers no way back.
    assert!(said.contains("Store\nDone("), "{said}");
    assert!(!said.contains("token-neu"), "{said}");
    assert_eq!(desk.login(), (hass.url(), entry(&hass.url(), "token-neu")));
    let backup = fs::read_to_string(desk.directory.path().join("config.toml.bak"));
    assert_eq!(backup.unwrap(), before);
}

/// The hint below the field has an example already.
#[tokio::test]
async fn the_window_says_briefly_what_is_wrong_with_an_address() {
    let mut desk = Desk::new();
    desk.language = Language::En;
    let (_attempt, steps) = desk.start();
    begin(&steps).await;
    let Step::Ask(question, answer) = next(&steps).await else {
        panic!("no question");
    };
    assert!(question.hint.unwrap().contains("http://192.168.1.20:8123"));
    answer.send("ha.local:8123".into()).unwrap();
    let Step::Refuse(reason) = next(&steps).await else {
        panic!("not refused");
    };
    assert_eq!(reason, "The address has to start with http:// or https://.");
}

#[tokio::test]
async fn whoever_cancels_keeps_the_old_login() {
    // At the guide, the address, the token, while connecting and while waiting
    // for the answer to the token.
    for at in 0..5 {
        let desk = Desk::new();
        let hass = FakeHass::start().await;
        let (mut attempt, steps) = desk.start();
        let mut peer = None;
        let mut raw = None;
        let mut open = None;
        match at {
            0 => open = Some(next(&steps).await),
            1 | 2 => {
                begin(&steps).await;
                open = Some(next(&steps).await);
                if at == 2 {
                    let Some(Step::Ask(_, answer)) = open else {
                        panic!("no question");
                    };
                    answer.send(hass.url()).unwrap();
                    open = Some(next(&steps).await);
                }
            }
            _ => {
                begin(&steps).await;
                enter(&steps, &hass.url(), Some("token-neu")).await;
                if at == 3 {
                    raw = Some(hass.accept_raw().await);
                } else {
                    let mut connection = hass.accept().await;
                    connection.token().await;
                    peer = Some(connection);
                }
            }
        }
        assert!(attempt.cancel(), "{at}");
        if let Some(peer) = &mut peer {
            assert!(is_closed(peer).await);
            // Too late: this answer must not store anything.
            peer.accept_token().await;
        }
        if let Some(mut raw) = raw {
            let mut bytes = Vec::new();
            let read = tokio::io::AsyncReadExt::read_to_end(&mut raw, &mut bytes);
            let _ = timeout(Duration::from_secs(5), read).await.unwrap();
        }
        while let Some(step) = until_end(&steps).await {
            assert!(matches!(step, Step::Wait(_)), "{at}: {step:?}");
        }
        drop(open);
        desk.assert_untouched();
    }
}

#[tokio::test]
async fn the_token_appears_in_no_error() {
    let desk = Desk::new();
    let hass = FakeHass::start().await;
    let (_attempt, steps) = desk.start();
    begin(&steps).await;
    enter(&steps, &hass.url(), Some("geheim ist das")).await;
    let refused = next(&steps).await;
    assert!(matches!(&refused, Step::Refuse(_)));
    let Step::AskSecret(answer) = next(&steps).await else {
        panic!("not asked again");
    };
    answer.send(Some(Secret::new("geheim"))).unwrap();
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    let (said, result) = rest(&steps).await;
    let error = result.unwrap_err();
    assert!(error.contains("versuche es damit noch einmal"), "{error}");
    assert!(said.contains("RejectSecret"), "{said}");
    assert!(!format!("{refused:?}{said}").contains("geheim"), "{said}");
    desk.assert_untouched();
}

/// The user only has to correct the address then, or to start Home Assistant.
#[tokio::test]
async fn a_token_that_nobody_has_seen_is_not_rejected() {
    let desk = Desk::new();
    let (_attempt, steps) = desk.start();
    begin(&steps).await;
    enter(&steps, "http://127.0.0.1:1", Some("token-neu")).await;
    let (said, result) = rest(&steps).await;
    let error = result.unwrap_err();
    assert!(error.contains("nicht erreichbar"), "{error}");
    assert!(!said.contains("RejectSecret"), "{said}");
}

/// Such as if the user breaks the file in an editor just now.
#[tokio::test]
async fn if_the_address_cannot_be_stored_the_old_token_comes_back() {
    let old = entry(OLD, TOKEN);
    for (previous, fault) in [
        (Some(old.as_str()), Fault::None),
        (Some(&old), Fault::Undoing),
        // Not usable, but not for this login to throw away.
        (Some(TOKEN), Fault::None),
        (None, Fault::None),
        (None, Fault::Undoing),
    ] {
        let mut desk = Desk::new();
        desk.keys = previous.map_or_else(Keys::default, Keys::with_entry);
        desk.fault = fault;
        let hass = FakeHass::start().await;
        let (_attempt, steps) = desk.start();
        begin(&steps).await;
        enter(&steps, &hass.url(), Some("token-neu")).await;
        let mut peer = hass.accept().await;
        peer.token().await;
        fs::write(desk.config(), "[[page]\n").unwrap();
        peer.accept_token().await;
        let error = rest(&steps).await.1.unwrap_err();
        assert!(error.contains("Zeile 1"), "{error}");
        let is_undone = fault == Fault::None;
        assert_eq!(error.contains("Schlüsselbund verstummt"), !is_undone);
        let new = entry(&hass.url(), "token-neu");
        let left = if is_undone { previous } else { Some(&*new) };
        assert_eq!(desk.keys.entry().as_deref(), left);
    }
}

/// The keyring may ask for its password. Until that is there, nothing is stored,
/// and nobody has to wait for it.
#[tokio::test]
async fn reading_the_previous_token_can_be_cancelled() {
    let mut desk = Desk::new();
    desk.fault = Fault::Reading;
    let hass = FakeHass::start().await;
    let (mut attempt, steps) = desk.start();
    begin(&steps).await;
    enter(&steps, &hass.url(), Some("token-neu")).await;
    hass.accept().await.authenticate().await;
    assert!(matches!(next(&steps).await, Step::Wait(_)));
    sleep(Duration::from_millis(100)).await;
    assert!(attempt.cancel());
    assert!(until_end(&steps).await.is_none());
    desk.assert_untouched();
}

/// In the window and in a terminal, or in two of either.
#[tokio::test]
async fn two_logins_at_once_do_not_mix() {
    let desk = Desk::new();
    let servers = [FakeHass::start().await, FakeHass::start().await];
    let attempts = [desk.start(), desk.start()];
    let mut peers = Vec::new();
    for (number, (hass, (_, steps))) in servers.iter().zip(&attempts).enumerate() {
        begin(steps).await;
        let token = format!("token-{number}");
        enter(steps, &hass.url(), Some(&token)).await;
        let mut peer = hass.accept().await;
        peer.token().await;
        peers.push(peer);
    }
    for peer in &mut peers {
        peer.accept_token().await;
    }
    for (_, steps) in &attempts {
        rest(steps).await.1.unwrap();
    }
    let (address, stored) = desk.login();
    let number = servers.iter().position(|hass| hass.url() == address);
    let token = format!("token-{}", number.unwrap());
    assert_eq!(stored, entry(&address, &token));
}

#[tokio::test]
async fn an_address_cannot_disguise_itself_in_the_window() {
    for address in disguises("http://evil.example") {
        let desk = Desk::new();
        let quoted = serde_json::to_string(&address).unwrap();
        let config = format!("{DEFAULT}\n[home]\nurl = {quoted}\n");
        fs::write(desk.config(), config).unwrap();
        let (_attempt, steps) = desk.start();
        let Step::Explain(guide, seen) = next(&steps).await else {
            panic!("no guide");
        };
        let page = "http://evil.example/profile";
        assert_eq!(guide.page.as_deref(), Some(page));
        seen.send(()).unwrap();
        let Step::Ask(question, _answer) = next(&steps).await else {
            panic!("no question");
        };
        assert_eq!(question.default.as_deref(), Some("http://evil.example"));
    }
}
