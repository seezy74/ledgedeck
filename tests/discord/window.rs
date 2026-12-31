//! The same login, led by the settings window.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::Receiver;
use ledgedeck::config::default_text;
use ledgedeck::discord::client::Services;
use ledgedeck::discord::setup;
use ledgedeck::i18n::{Language, speak};
use ledgedeck::secrets::{Secret, Store};
use ledgedeck::settings::connections::attempt::{Attempt, Step};
use serde_json::json;
use tempfile::TempDir;
use tokio::sync::Notify;
use tokio::time::{Instant, timeout};

use crate::common::discord::{CLIENT_ID, FakeDiscord, FakeEndpoint, MemoryStore, Peer, voice};

const DEFAULT: &str = default_text(Language::De);

const OTHER_ID: &str = "42";

/// A keyring that takes its time to store something, if the test wants that.
#[derive(Clone, Default)]
struct Keyring {
    store: MemoryStore,
    held: Option<Arc<Notify>>,
}

impl Store for Keyring {
    async fn get(&self, kind: &str) -> anyhow::Result<Option<Secret>> {
        self.store.get(kind).await
    }

    async fn set(&self, kind: &str, value: Secret) -> anyhow::Result<()> {
        if let Some(held) = &self.held {
            held.notified().await;
        }
        self.store.set(kind, value).await
    }

    async fn delete(&self, kind: &str) -> anyhow::Result<()> {
        self.store.delete(kind).await
    }
}

/// An earlier login and everything that could disturb it.
struct Desk {
    directory: TempDir,
    keyring: Keyring,
    tokens: FakeEndpoint,
    told: Arc<Mutex<Vec<String>>>,
}

impl Desk {
    async fn new(keyring: Keyring) -> (Self, FakeDiscord) {
        let desk = Self {
            directory: tempfile::tempdir().unwrap(),
            keyring,
            tokens: FakeEndpoint::start().await,
            told: Arc::default(),
        };
        desk.keyring.store.put_tokens_of(OTHER_ID, "old", 100);
        fs::write(desk.path().join("config.toml"), Self::config(OTHER_ID)).unwrap();
        let discord = FakeDiscord::start(desk.path(), 0);
        (desk, discord)
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn config(client_id: &str) -> String {
        format!("{DEFAULT}\n[discord]\nclient_id = \"{client_id}\" # meine\n")
    }

    fn start(&self) -> (Attempt, Receiver<Step>) {
        let services = Services {
            runtime_dir: self.path().to_owned(),
            store: self.keyring.clone(),
            endpoint: self.tokens.endpoint(),
        };
        let config = self.path().join("config.toml");
        let told = self.told.clone();
        let login = async move |window: &mut _| {
            // For good: the login has this thread for itself.
            std::mem::forget(speak(Language::De));
            setup::run(&services, &config, window).await
        };
        let tell = move |client_id: &str| {
            told.lock().unwrap().push(client_id.to_owned());
            Ok(true)
        };
        Attempt::start(login, tell).unwrap()
    }

    fn assert_login_of(&self, client_id: &str, name: &str) {
        let stored = self.keyring.store.tokens().unwrap();
        assert_eq!(stored["refresh_token"], format!("refresh-{name}"));
        assert_eq!(stored["client_id"], client_id);
        let config = fs::read_to_string(self.path().join("config.toml")).unwrap();
        assert_eq!(config, Self::config(client_id));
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

/// Answers the questions like somebody who knows the application ID.
async fn enter_id(steps: &Receiver<Step>) {
    let Step::Explain(guide, seen) = next(steps).await else {
        panic!("no guide");
    };
    assert!(guide.text.contains(guide.copy.unwrap()));
    assert!(guide.text.contains(&guide.page.unwrap()));
    seen.send(()).unwrap();
    let Step::Ask(question, answer) = next(steps).await else {
        panic!("no question");
    };
    assert_eq!(question.default.as_deref(), Some(OTHER_ID));
    answer.send(CLIENT_ID.into()).unwrap();
}

async fn waits(steps: &Receiver<Step>, text: &str) {
    match next(steps).await {
        Step::Wait(message) => assert!(message.contains(text), "{message}"),
        step => panic!("{step:?}"),
    }
}

/// Goes on to the last question of Discord before the login is stored.
async fn until_checked(desk: &Desk, peer: &mut Peer) {
    assert_eq!(peer.ready().await, CLIENT_ID);
    let request = peer.expect("AUTHORIZE").await;
    peer.answer(&request, json!({ "code": "code-1" })).await;
    desk.tokens.request().await.grant("new").await;
    peer.authenticate().await;
}

#[tokio::test]
async fn the_whole_way_to_a_login() {
    let (desk, discord) = Desk::new(Keyring::default()).await;
    let (_attempt, steps) = desk.start();
    enter_id(&steps).await;
    waits(&steps, "halbe Minute").await;
    let mut peer = discord.accept().await;
    until_checked(&desk, &mut peer).await;
    waits(&steps, "Autorisieren").await;
    waits(&steps, "Freigabe erhalten").await;
    // Only reads, and hangs up after that.
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    peer.answer(&request, voice(true, false)).await;
    assert!(peer.is_closed().await);
    assert!(matches!(next(&steps).await, Step::Store));
    let Step::Done(Ok(message)) = next(&steps).await else {
        panic!("no result");
    };
    assert!(message.contains("Mikro stumm, Ton an"), "{message}");
    assert!(message.contains("verbindet sich jetzt neu"), "{message}");
    assert!(steps.recv().await.is_err());
    desk.assert_login_of(CLIENT_ID, "new");
    assert_eq!(*desk.told.lock().unwrap(), [CLIENT_ID]);
}

/// How far the attempt has got when the user closes the dialog.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
enum At {
    Guide,
    Question,
    Connecting,
    Consent,
    Exchange,
    Voice,
}

#[tokio::test]
async fn whoever_cancels_keeps_the_old_login() {
    for at in [
        At::Guide,
        At::Question,
        At::Connecting,
        At::Consent,
        At::Exchange,
        At::Voice,
    ] {
        for by_dropping in [false, true] {
            let (desk, discord) = Desk::new(Keyring::default()).await;
            let (mut attempt, steps) = desk.start();
            let mut held = Vec::new();
            let mut peer = None;
            if at <= At::Question {
                held.push(next(&steps).await);
            }
            if at == At::Question {
                let Some(Step::Explain(_, seen)) = held.pop() else {
                    panic!("no guide");
                };
                seen.send(()).unwrap();
                held.push(next(&steps).await);
            }
            if at >= At::Connecting {
                enter_id(&steps).await;
                peer = Some(discord.accept().await);
            }
            let mut exchange = None;
            if let Some(peer) = &mut peer {
                match at {
                    At::Consent | At::Exchange => {
                        peer.ready().await;
                        let request = peer.expect("AUTHORIZE").await;
                        if at == At::Exchange {
                            peer.answer(&request, json!({ "code": "code-1" })).await;
                            exchange = Some(desk.tokens.request().await);
                        }
                    }
                    At::Voice => {
                        until_checked(&desk, peer).await;
                        peer.expect("GET_VOICE_SETTINGS").await;
                    }
                    _ => {
                        peer.frame().await;
                    }
                }
            }
            if by_dropping {
                drop(attempt);
            } else {
                assert!(attempt.cancel(), "{at:?}");
            }
            if let Some(peer) = &mut peer {
                let closed = timeout(Duration::from_secs(5), peer.is_closed());
                assert!(closed.await.unwrap(), "{at:?}");
            }
            drop(exchange);
            // Nothing is said any more either.
            while let Some(step) = until_end(&steps).await {
                assert!(matches!(step, Step::Wait(_)), "{at:?}: {step:?}");
            }
            desk.assert_login_of(OTHER_ID, "old");
            assert!(desk.told.lock().unwrap().is_empty());
        }
    }
}

/// Between the keyring and the configuration there is no way out.
#[tokio::test]
async fn a_login_that_is_being_stored_is_completed() {
    let held = Arc::new(Notify::new());
    let keyring = Keyring {
        held: Some(held.clone()),
        ..Keyring::default()
    };
    let (desk, discord) = Desk::new(keyring).await;
    let (mut attempt, steps) = desk.start();
    enter_id(&steps).await;
    let mut peer = discord.accept().await;
    until_checked(&desk, &mut peer).await;
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    // Up to here it can be cancelled, but not once it is at the keyring.
    peer.answer(&request, voice(false, false)).await;
    let lock = fs::File::open(desk.path()).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while lock.try_lock().is_ok() {
        lock.unlock().unwrap();
        assert!(Instant::now() < end, "nobody takes a turn");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!attempt.cancel());
    desk.assert_login_of(OTHER_ID, "old");
    held.notify_one();
    // As when the window closes: it waits for the end.
    tokio::task::spawn_blocking(move || attempt.end())
        .await
        .unwrap();
    desk.assert_login_of(CLIENT_ID, "new");
    assert_eq!(*desk.told.lock().unwrap(), [CLIENT_ID]);
}

/// What to do next is different from the terminal, the rest is the same.
#[tokio::test]
async fn errors_fit_the_window_and_name_no_secret() {
    let (desk, discord) = Desk::new(Keyring::default()).await;
    for (message, hint) in [
        ("Missing \"redirect_uri\" in request.", "Save Changes"),
        ("access_denied", "Abbrechen"),
    ] {
        let (_attempt, steps) = desk.start();
        enter_id(&steps).await;
        let mut peer = discord.accept().await;
        peer.ready().await;
        let request = peer.expect("AUTHORIZE").await;
        peer.reject(&request, 5000, message).await;
        let error = loop {
            if let Step::Done(result) = next(&steps).await {
                break result.unwrap_err();
            }
        };
        assert!(error.contains(hint), "{error}");
        assert!(error.contains("ersuche es"), "{error}");
        assert!(!error.contains("ledgedeck setup"), "{error}");
    }
    let (_attempt, steps) = desk.start();
    enter_id(&steps).await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    let request = peer.expect("AUTHORIZE").await;
    peer.answer(&request, json!({ "code": "code-1" })).await;
    desk.tokens.request().await.grant("new").await;
    let request = peer.expect("AUTHENTICATE").await;
    peer.reject(&request, 4009, "Invalid token").await;
    let mut said = String::new();
    while let Ok(step) = steps.recv().await {
        said += &format!("{step:?}\n");
    }
    assert!(said.contains("Done(Err("), "{said}");
    for secret in ["code-1", "access-", "refresh-"] {
        assert!(!said.contains(secret), "{said}");
    }
    desk.assert_login_of(OTHER_ID, "old");
}
