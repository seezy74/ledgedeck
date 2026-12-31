use std::cell::RefCell;
use std::io;
use std::sync::Once;
use std::time::Duration;

use ledgedeck::discord::Input;
use ledgedeck::i18n::{Language, speak};
use ledgedeck::state::Link;
use serde_json::json;
use tokio::time::Instant;

use super::client::{link, online};
use crate::common::discord::{CLIENT_ID, Deck, MemoryStore, voice};

const SECOND: Duration = Duration::from_secs(1);
const LONG: Duration = Duration::from_secs(3600);

async fn deck_with(store: MemoryStore) -> (Deck, crate::common::discord::FakeDiscord) {
    let deck = Deck::start(store).await;
    let discord = deck.discord();
    deck.configure(Some(CLIENT_ID));
    (deck, discord)
}

#[tokio::test(start_paused = true)]
async fn an_unconfigured_deck_only_asks_for_a_login() {
    let deck = Deck::start(MemoryStore::with_tokens("old", 100)).await;
    let discord = deck.discord();
    deck.tap_mic();
    assert!(deck.is_unchanged_for(SECOND).await);
    deck.configure(None);
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    assert!(!discord.is_called_within(LONG).await);
    assert!(deck.is_unchanged_for(SECOND).await);
}

#[tokio::test(start_paused = true)]
async fn without_tokens_a_login_is_needed_and_then_used() {
    let (deck, discord) = deck_with(MemoryStore::default()).await;
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    assert!(!discord.is_called_within(LONG).await);

    deck.store.put_tokens("new", 100);
    deck.input(Input::NewLogin("42".into()));
    let mut peer = discord.accept().await;
    assert_eq!(peer.ready().await, "42");
    assert_eq!(peer.authenticate().await, "access-new");
}

#[tokio::test(start_paused = true)]
async fn an_invalid_token_is_renewed_exactly_once() {
    let (deck, discord) = Deck::with_discord().await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    let request = peer.expect("AUTHENTICATE").await;
    peer.reject(&request, 4009, "Invalid token").await;

    let request = deck.tokens.request().await;
    assert_eq!(request.form["grant_type"], "refresh_token");
    assert_eq!(request.form["refresh_token"], "refresh-old");
    assert_eq!(request.form["client_id"], CLIENT_ID);
    assert!(!request.form.contains_key("client_secret"));
    let agent = format!("user-agent: ledgedeck/{}", env!("CARGO_PKG_VERSION"));
    assert!(request.head.to_lowercase().contains(&agent));
    request.grant("new").await;

    let mut peer = discord.accept().await;
    peer.ready().await;
    let request = peer.expect("AUTHENTICATE").await;
    assert_eq!(request.args["access_token"], "access-new");
    // Saved before it is used.
    let saved = deck.store.tokens().unwrap();
    assert_eq!(saved["refresh_token"], "refresh-new");
    peer.reject(&request, 4009, "Invalid token").await;

    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    assert!(!discord.is_called_within(LONG).await);
    assert!(!deck.tokens.is_called_within(LONG).await);

    // A reload of the same configuration is no new login.
    deck.configure(Some(CLIENT_ID));
    assert!(!discord.is_called_within(LONG).await);
    deck.store.put_tokens("newer", 100);
    deck.input(Input::NewLogin(CLIENT_ID.into()));
    discord.accept().await.welcome(false, false).await;
}

#[tokio::test(start_paused = true)]
async fn a_rejected_renewal_needs_a_login() {
    for status in [400, 401] {
        let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
        let request = deck.tokens.request().await;
        request
            .answer(status, "", "{\"error\":\"invalid_grant\"}")
            .await;
        assert_eq!(deck.state().await, link(Link::NeedsLogin));
        assert!(!deck.tokens.is_called_within(LONG).await);
        assert!(!discord.is_called_within(LONG).await);
    }
}

#[tokio::test(start_paused = true)]
async fn a_token_about_to_expire_is_renewed_first() {
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
    deck.tokens.request().await.grant("new").await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    assert_eq!(peer.authenticate().await, "access-new");
    assert_eq!(deck.store.tokens().unwrap()["access_token"], "access-new");
}

/// Without a new refresh token the previous one stays valid, and a token that
/// never lives for a day is not renewed at every attempt.
#[tokio::test(start_paused = true)]
async fn a_renewal_may_keep_the_refresh_token_and_be_short() {
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 0)).await;
    let body = json!({ "access_token": "access-new", "expires_in": 3600 });
    let request = deck.tokens.request().await;
    request.answer(200, "", &body.to_string()).await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    assert_eq!(peer.authenticate().await, "access-new");
    let saved = deck.store.tokens().unwrap();
    assert_eq!(saved["refresh_token"], "refresh-old");
    drop(peer);
    discord.accept().await.welcome(false, false).await;
}

#[tokio::test(start_paused = true)]
async fn an_unavailable_endpoint_is_no_rejection() {
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 0)).await;
    let mut begin = Instant::now();
    for (status, headers, delay) in [
        (500, "", 1),
        (429, "retry-after: 120\r\n", 120),
        (403, "", 4),
        (302, "location: http://127.0.0.1:1/\r\n", 8),
        (200, "", 16),
    ] {
        let request = deck.tokens.request().await;
        request.answer(status, headers, "").await;
        if status == 500 {
            assert_eq!(deck.state().await, link(Link::Offline));
        }
        begin = Instant::now();
        assert!(deck.is_unchanged_for(delay * SECOND - SECOND / 10).await);
    }
    deck.tokens.request().await.grant("new").await;
    assert_eq!(begin.elapsed().as_secs(), 16);
    discord.accept().await.welcome(false, false).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, online(false, false));
}

#[tokio::test(start_paused = true)]
async fn a_silent_endpoint_is_given_up_after_15_seconds() {
    let (deck, _discord) = deck_with(MemoryStore::with_tokens("old", 0)).await;
    let begin = Instant::now();
    let _request = deck.tokens.request().await;
    assert_eq!(deck.state().await, link(Link::Offline));
    assert_eq!(begin.elapsed().as_secs(), 15);
}

/// The renewal comes a day early, so it can wait.
#[tokio::test(start_paused = true)]
async fn a_token_that_still_counts_is_used_if_it_cannot_be_renewed() {
    for status in [403, 429, 500, 503] {
        let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
        let request = deck.tokens.request().await;
        request.answer(status, "retry-after: 120\r\n", "").await;
        let mut peer = discord.accept().await;
        peer.welcome(false, false).await;
        assert_eq!(deck.store.tokens().unwrap()["access_token"], "access-old");
        drop(peer);
        // Not again at every attempt, but the next deck tries.
        let mut peer = discord.accept().await;
        peer.ready().await;
        assert_eq!(peer.authenticate().await, "access-old");
        assert!(!deck.tokens.is_called_within(SECOND).await);
        let deck = deck.killed_and_restarted().await;
        deck.tokens.request().await.grant("new").await;
        let mut peer = discord.accept().await;
        peer.ready().await;
        assert_eq!(peer.authenticate().await, "access-new");
    }

    // Nobody answers at all.
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
    drop(deck.tokens.request().await);
    discord.accept().await.welcome(false, false).await;
}

#[tokio::test(start_paused = true)]
async fn a_rejected_token_is_not_used_again_if_it_cannot_be_renewed() {
    let (deck, discord) = Deck::with_discord().await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    let request = peer.expect("AUTHENTICATE").await;
    peer.reject(&request, 4009, "Invalid token").await;
    for _ in 0..3 {
        deck.tokens.request().await.answer(500, "", "").await;
    }
    deck.tokens.request().await.grant("new").await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    assert_eq!(peer.authenticate().await, "access-new");
}

/// Discord is confused, but the login is not to blame.
#[tokio::test(start_paused = true)]
async fn a_renewed_token_that_is_refused_for_another_reason_is_tried_again() {
    let _german = speak(Language::De);
    listen();
    let (deck, discord) = Deck::with_discord().await;
    let refuse = async |token: &str| {
        let mut peer = discord.accept().await;
        peer.ready().await;
        let request = peer.expect("AUTHENTICATE").await;
        assert_eq!(request.args["access_token"], token);
        peer.reject(&request, 5000, "Unknown access-old").await;
        assert!(peer.is_closed().await);
    };
    refuse("access-old").await;
    deck.tokens.request().await.grant("new").await;
    let renewed = Instant::now();
    refuse("access-new").await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, link(Link::Offline));
    // With growing delays, and without another renewal for an hour.
    let mut attempts = 0;
    while renewed.elapsed() < LONG {
        refuse("access-new").await;
        attempts += 1;
    }
    assert!(renewed.elapsed() < LONG + 31 * SECOND);
    assert!((115..=125).contains(&attempts), "{attempts}");
    let request = deck.tokens.request().await;
    request.grant("newer").await;
    refuse("access-newer").await;
    assert!(!deck.tokens.is_called_within(29 * SECOND).await);
    // Neither has the user been asked to sign in.
    while let Ok(state) = tokio::time::timeout(SECOND, deck.state()).await {
        assert_ne!(state, link(Link::NeedsLogin));
    }
    discord.accept().await.welcome(false, false).await;

    let text = log();
    assert!(text.contains("Code 5000"), "{text}");
    assert!(!text.contains("access-"), "{text}");
    // Once for each renewal and once for all attempts in between.
    assert_eq!(text.matches("Code 5000").count(), 3, "{text}");
}

/// Whatever else Discord has answered in between.
#[tokio::test(start_paused = true)]
async fn a_clear_rejection_of_a_renewed_token_needs_a_login() {
    let _german = speak(Language::De);
    listen();
    let (deck, discord) = Deck::with_discord().await;
    for (token, code) in [
        ("access-old", 5000),
        ("access-new", 5000),
        ("access-new", 4009),
    ] {
        let mut peer = discord.accept().await;
        peer.ready().await;
        let request = peer.expect("AUTHENTICATE").await;
        assert_eq!(request.args["access_token"], token);
        peer.reject(&request, code, "no").await;
        if token == "access-old" {
            deck.tokens.request().await.grant("new").await;
        }
    }
    while deck.state().await != link(Link::NeedsLogin) {}
    assert!(!discord.is_called_within(LONG).await);
    assert!(log().contains("Code 4009"));

    // The other way of saying it.
    let (deck, discord) = Deck::with_discord().await;
    for token in ["access-old", "access-new"] {
        let mut peer = discord.accept().await;
        peer.ready().await;
        let request = peer.expect("AUTHENTICATE").await;
        assert_eq!(request.args["access_token"], token);
        peer.close(4003).await;
        if token == "access-old" {
            deck.tokens.request().await.grant("new").await;
        }
    }
    while deck.state().await != link(Link::NeedsLogin) {}
}

#[tokio::test(start_paused = true)]
async fn a_locked_keyring_is_no_missing_login() {
    let store = MemoryStore::with_tokens("old", 100);
    store.lock(true);
    let (deck, discord) = deck_with(store).await;
    assert_eq!(deck.state().await, link(Link::Offline));
    assert!(!discord.is_called_within(100 * SECOND).await);
    deck.store.lock(false);
    discord.accept().await.welcome(false, false).await;
}

/// The old refresh token may be worthless by then.
#[tokio::test(start_paused = true)]
async fn renewed_tokens_wait_for_the_keyring() {
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
    let request = deck.tokens.request().await;
    deck.store.lock(true);
    request.grant("new").await;
    assert_eq!(deck.state().await, link(Link::Offline));
    assert!(!deck.tokens.is_called_within(100 * SECOND).await);
    deck.store.lock(false);
    let mut peer = discord.accept().await;
    peer.ready().await;
    assert_eq!(peer.authenticate().await, "access-new");
    assert_eq!(deck.store.tokens().unwrap()["access_token"], "access-new");
}

/// `ledgedeck setup discord` ends while the deck waits for the endpoint.
#[tokio::test(start_paused = true)]
async fn a_renewal_does_not_overwrite_a_new_login() {
    for client_id in [None, Some(CLIENT_ID)] {
        let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
        let request = deck.tokens.request().await;
        match client_id {
            None => deck.store.put_tokens("mine", 100),
            Some(id) => deck.store.put_tokens_of(id, "mine", 100),
        }
        request.grant("renewed").await;
        let mut peer = discord.accept().await;
        peer.ready().await;
        assert_eq!(peer.authenticate().await, "access-mine");
        assert_eq!(deck.store.tokens().unwrap()["access_token"], "access-mine");
    }
}

/// The new login may have ended the old one.
#[tokio::test(start_paused = true)]
async fn a_new_login_counts_although_the_old_one_cannot_be_renewed() {
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
    let request = deck.tokens.request().await;
    deck.store.put_tokens_of(CLIENT_ID, "mine", 100);
    request.answer(400, "", "").await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    assert_eq!(peer.authenticate().await, "access-mine");
}

#[tokio::test(start_paused = true)]
async fn a_new_login_in_the_keyring_makes_the_renewal_unnecessary() {
    let (deck, discord) = Deck::with_discord().await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    let request = peer.expect("AUTHENTICATE").await;
    deck.store.put_tokens_of(CLIENT_ID, "mine", 100);
    peer.reject(&request, 4009, "Invalid token").await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    let request = peer.expect("AUTHENTICATE").await;
    assert_eq!(request.args["access_token"], "access-mine");
    // It is a login like any other and may be renewed once.
    peer.reject(&request, 4009, "Invalid token").await;
    let request = deck.tokens.request().await;
    assert_eq!(request.form["refresh_token"], "refresh-mine");
}

#[tokio::test(start_paused = true)]
async fn a_renewed_login_says_which_application_it_belongs_to() {
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
    deck.tokens.request().await.grant("new").await;
    discord.accept().await.welcome(false, false).await;
    assert_eq!(deck.store.tokens().unwrap()["client_id"], CLIENT_ID);
}

/// The tokens of another application are neither used nor overwritten.
#[tokio::test(start_paused = true)]
async fn a_login_of_another_application_is_none() {
    let store = MemoryStore::default();
    store.put_tokens_of("42", "other", 1);
    let (deck, discord) = deck_with(store).await;
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    assert!(!deck.tokens.is_called_within(LONG).await);
    assert!(!discord.is_called_within(LONG).await);

    // Another application is set up while the old login is being renewed.
    let (deck, discord) = deck_with(MemoryStore::with_tokens("old", 23)).await;
    let request = deck.tokens.request().await;
    deck.store.put_tokens_of("42", "other", 100);
    request.grant("renewed").await;
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    assert_eq!(deck.store.tokens().unwrap()["access_token"], "access-other");
    deck.input(Input::NewLogin("42".into()));
    let mut peer = discord.accept().await;
    assert_eq!(peer.ready().await, "42");
    assert_eq!(peer.authenticate().await, "access-other");
}

#[tokio::test(start_paused = true)]
async fn a_revoked_access_leads_to_a_login() {
    let (deck, discord, mut peer) = Deck::online(true, false).await;
    peer.close(4003).await;
    assert_eq!(deck.state().await, link(Link::Offline));
    let request = deck.tokens.request().await;
    request.answer(400, "", "").await;
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    assert!(!discord.is_called_within(LONG).await);
}

#[tokio::test(start_paused = true)]
async fn a_changed_application_reconnects_and_a_removed_one_stops() {
    let (deck, discord, mut peer) = Deck::online(true, false).await;
    // Other changes of the configuration do not matter.
    deck.configure(Some(CLIENT_ID));
    peer.idle(62 * SECOND, &voice(true, false)).await;
    assert!(deck.is_unchanged_for(SECOND).await);

    deck.configure(Some("42"));
    assert_eq!(deck.state().await, link(Link::Offline));
    assert!(peer.is_closed().await);
    let mut peer = discord.accept().await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(peer.ready().await, "42");
    peer.authenticate().await;

    deck.configure(None);
    assert_eq!(deck.state().await, link(Link::Offline));
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    while !peer.is_closed().await {}
    assert!(!discord.is_called_within(LONG).await);
}

thread_local! {
    /// Every test runs on a thread of its own.
    static LOG: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

struct ThreadLog;

impl io::Write for ThreadLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// To be called before anything is logged.
fn listen() {
    static ONCE: Once = Once::new();
    // Global, because `tracing` remembers for all threads that nobody listens.
    ONCE.call_once(|| {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .with_writer(|| ThreadLog)
            .init();
    });
}

/// What this test has logged since the last call.
fn log() -> String {
    String::from_utf8(LOG.take()).unwrap()
}

/// Afterwards the log has to show which of the two has changed what, and when.
#[tokio::test(start_paused = true)]
async fn every_change_of_the_voice_state_is_logged_once_with_its_reason() {
    let _german = speak(Language::De);
    listen();
    let deck = Deck::with_saved(true, false).await;
    let discord = deck.discord();
    deck.configure(Some(CLIENT_ID));
    let mut peer = discord.accept().await;
    peer.greet(false, false).await;
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    peer.answer(&request, voice(true, false)).await;
    peer.push(&voice(false, false)).await;
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    peer.answer(&request, voice(true, false)).await;
    peer.idle(62 * SECOND, &voice(true, false)).await;
    while deck.is_changed().await {}
    deck.tap_sound();
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    peer.answer(&request, voice(true, true)).await;
    peer.idle(SECOND, &voice(true, true)).await;
    drop(peer);
    let mut peer = discord.accept().await;
    peer.welcome(true, true).await;
    peer.idle(SECOND, &voice(true, true)).await;

    let text = log();
    let lines: Vec<_> = text
        .lines()
        .filter_map(|line| {
            line.split_once("ledgedeck::discord::client: ")?
                .1
                .split_once(": ")
        })
        .filter(|(who, _)| *who == "Discord" || *who == "An Discord")
        .map(|(who, what)| format!("{who}: {what}"))
        .collect();
    let expected = [
        "Discord: verbindet",
        "An Discord: Wiederherstellung mute=true",
        "Discord: verbunden mute=false deaf=false",
        "Discord: verbunden mute=true deaf=false",
        "An Discord: Schutz nach dem Verbinden mute=true",
        "Discord: verbunden mute=false deaf=false",
        "Discord: verbunden mute=true deaf=false",
        "An Discord: Tipp deaf=true",
        "Discord: verbunden mute=true deaf=true",
        "Discord: nicht verbunden",
        "Discord: verbindet",
        "An Discord: Bekräftigung mute=true deaf=true",
        "Discord: verbunden mute=true deaf=true",
    ];
    assert_eq!(lines, expected, "{text}");
}

/// Discord quotes tokens in some of its messages. Also: one line per reason,
/// however often it is tried.
#[tokio::test(start_paused = true)]
async fn the_log_is_short_and_contains_no_secrets() {
    let _german = speak(Language::De);
    listen();
    let (deck, discord) = Deck::with_discord().await;
    let mut peer = discord.accept().await;
    peer.ready().await;
    let request = peer.expect("AUTHENTICATE").await;
    peer.reject(&request, 4009, "Invalid token access-old")
        .await;
    deck.tokens.request().await.grant("new").await;
    let mut peer = discord.accept().await;
    peer.welcome(false, false).await;
    deck.tap_mic();
    let request = loop {
        // The command is dropped as long as the deck is not online.
        if deck.state().await.voice.is_some() {
            deck.tap_mic();
            break peer.expect("SET_VOICE_SETTINGS").await;
        }
    };
    peer.reject(&request, 4006, "access-new").await;
    peer.push(&voice(true, false)).await;
    drop((peer, discord));
    std::fs::remove_file(deck.runtime_dir.path().join("discord-ipc-0")).unwrap();
    tokio::time::sleep(LONG).await;

    // A state that cannot be saved is tried again with every heartbeat.
    let (deck, discord) = Deck::with_discord().await;
    std::fs::write(deck.voice_file.parent().unwrap(), "in the way").unwrap();
    let mut peer = discord.accept().await;
    peer.welcome(false, false).await;
    peer.idle(62 * SECOND, &voice(false, false)).await;

    let text = log();
    assert!(!text.contains("access-"), "{text}");
    assert!(!text.contains("refresh-"), "{text}");
    assert_eq!(text.matches("Mit Discord verbunden").count(), 2, "{text}");
    assert_eq!(text.matches("nicht gespeichert").count(), 1, "{text}");
    assert_eq!(text.matches("Discord läuft nicht").count(), 1, "{text}");
    assert_eq!(text.matches("Code 4009").count(), 1, "{text}");
    assert!(!text.contains(CLIENT_ID), "{text}");
}
