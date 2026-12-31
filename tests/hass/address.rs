//! The token is only ever sent to the address it was entered for, whatever the
//! configuration says.

use std::time::Duration;

use ledgedeck::hass::{Input, list};
use ledgedeck::i18n::{Language, speak};
use ledgedeck::settings::home::source::{self, LIMIT, Problem};
use ledgedeck::state::{Event, Link, NoLogin};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::fake::{Deck, FakeHass, Keys, TOKEN, disguises, entry, home};

const HOUR: Duration = Duration::from_secs(3600);

/// What the keyring may have while the configuration says `url`, although nobody
/// has entered a token for that.
fn entries_for_others(url: &str) -> Vec<String> {
    vec![
        entry("http://192.0.2.1:8123", TOKEN),
        // The token would travel in the clear.
        entry(&url.replace("http://", "https://"), TOKEN),
        entry(&format!("{url}/ha"), TOKEN),
        entry(&url.replace("127.0.0.1", "localhost"), TOKEN),
        // Without any address.
        TOKEN.to_owned(),
        format!("{{\"token\":\"{TOKEN}\"}}"),
        format!("{{\"address\":null,\"token\":\"{TOKEN}\"}}"),
        format!("{{\"address\":\"\",\"token\":\"{TOKEN}\"}}"),
        format!("\"{TOKEN}\""),
    ]
}

#[tokio::test(start_paused = true)]
async fn the_deck_sends_the_token_to_nobody_else() {
    let mut told = Vec::new();
    let other = FakeHass::start().await;
    for entry in entries_for_others(&other.url()) {
        let deck = Deck::start(Keys::with_entry(&entry));
        deck.configure(Some(home(&other.url(), &[], &["light.a"], &[])));
        told.extend(other.overhear(HOUR).await);
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// Any program can say on the bus that there is a new login.
#[tokio::test(start_paused = true)]
async fn news_of_a_login_do_not_move_the_token() {
    let (hass, other) = (FakeHass::start().await, FakeHass::start().await);
    let deck = Deck::with(&hass, &[], &["light.a"], &[]);
    hass.accept().await.authenticate().await;
    deck.input(Input::NewLogin(other.url()));
    let told = other.overhear(HOUR).await;
    assert_eq!(told, None);
}

#[tokio::test(start_paused = true)]
async fn the_list_sends_the_token_to_nobody_else() {
    let mut told = Vec::new();
    let other = FakeHass::start().await;
    for entry in entries_for_others(&other.url()) {
        let (keys, home) = (Keys::with_entry(&entry), home(&other.url(), &[], &[], &[]));
        let running = tokio::spawn(async move { list::fetch(&keys, &home).await });
        told.extend(other.overhear(HOUR).await);
        running.await.unwrap().unwrap_err();
    }
    assert!(told.is_empty(), "{told:#?}");
}

#[tokio::test]
async fn the_settings_window_sends_the_token_to_nobody_else() {
    let mut told = Vec::new();
    let other = FakeHass::start().await;
    for entry in entries_for_others(&other.url()) {
        let home = home(&other.url(), &[], &[], &[]);
        let (_fetch, answer) = source::fetch(Keys::with_entry(&entry), home, LIMIT).unwrap();
        told.extend(other.overhear(Duration::from_millis(100)).await);
        answer.await.unwrap().unwrap_err();
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// The right address answers, but would like to have the deck somewhere else.
#[tokio::test(start_paused = true)]
async fn a_redirect_is_not_followed() {
    let (hass, other) = (FakeHass::start().await, FakeHass::start().await);
    let _deck = Deck::with(&hass, &[], &["light.a"], &[]);
    let there = other.url();
    for (status, there) in [
        (301, there.clone()),
        (302, there.replace("http://", "ws://") + "/api/websocket"),
        (307, there.clone()),
        (308, there + "/api/websocket"),
    ] {
        let mut stream = hass.accept_raw().await;
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            assert_ne!(stream.read_buf(&mut request).await.unwrap(), 0);
        }
        assert!(!String::from_utf8(request).unwrap().contains(TOKEN));
        let answer =
            format!("HTTP/1.1 {status} X\r\nlocation: {there}\r\ncontent-length: 0\r\n\r\n");
        stream.write_all(answer.as_bytes()).await.unwrap();
        // Shorter than the pause before the next attempt.
        let told = other.overhear(Duration::from_millis(500)).await;
        assert_eq!(told, None, "{status}");
    }
    // It goes on asking the right one.
    assert!(hass.is_called_within(HOUR).await);
}

/// As if somebody edits the file and takes it back.
#[tokio::test(start_paused = true)]
async fn the_deck_leaves_with_the_address_and_comes_back_with_it() {
    let (deck, hass, mut peer, _) = Deck::with_light().await;
    let other = FakeHass::start().await;
    for lights in [["light.a"], ["light.b"]] {
        deck.configure(Some(home(&other.url(), &[], &lights, &[])));
        assert_eq!(other.overhear(HOUR).await, None);
    }
    assert!(peer.is_closed().await);
    // As without a login, and once is enough.
    assert_eq!(deck.link().await, Link::Offline);
    assert_eq!(deck.link().await, Link::NeedsLogin);
    assert_eq!(
        deck.event().await,
        Event::HassNoLogin(NoLogin::OtherAddress)
    );
    assert!(deck.is_unchanged_for(HOUR).await);

    deck.configure(Some(home(&hass.url(), &[], &["light.a"], &[])));
    deck.connect_light(&hass).await;

    // Without any address in between it is the same.
    deck.configure(Some(home(&other.url(), &[], &["light.a"], &[])));
    while deck.event().await != Event::HassNoLogin(NoLogin::OtherAddress) {}
    deck.configure(None);
    assert_eq!(deck.link().await, Link::Offline);
    deck.configure(Some(home(&hass.url(), &[], &["light.a"], &[])));
    deck.connect_light(&hass).await;
    assert_eq!(other.overhear(HOUR).await, None);
}

#[tokio::test(start_paused = true)]
async fn a_new_login_opens_the_new_address() {
    let (deck, hass, _peer, _) = Deck::with_light().await;
    let other = FakeHass::start().await;
    deck.configure(Some(home(&other.url(), &[], &["light.a"], &[])));
    while deck.event().await != Event::HassNoLogin(NoLogin::OtherAddress) {}
    // The file has the address already, so only the setup can say that it is over.
    deck.keys.put(&entry(&other.url(), "token-new"));
    deck.input(Input::NewLogin(other.url()));
    let mut peer = other.accept().await;
    assert_eq!(peer.authenticate().await, "token-new");
    // And from now on the first one is another address.
    deck.configure(Some(home(&hass.url(), &[], &["light.a"], &[])));
    while deck.event().await != Event::HassNoLogin(NoLogin::OtherAddress) {}
    assert_eq!(hass.overhear(HOUR).await, None);
}

/// Every attempt counts towards a ban, and going there and back is no new login.
#[tokio::test(start_paused = true)]
async fn a_rejected_token_stays_rejected_after_a_detour() {
    let (hass, other) = (FakeHass::start().await, FakeHass::start().await);
    let deck = Deck::with(&hass, &[], &["light.a"], &[]);
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    while deck.event().await != Event::HassLink(Link::NeedsLogin) {}
    for url in [other.url(), hass.url()] {
        deck.configure(Some(home(&url, &[], &["light.a"], &[])));
        assert!(!hass.is_called_within(HOUR).await);
    }
    assert_eq!(other.overhear(HOUR).await, None);
}

#[tokio::test(start_paused = true)]
async fn the_same_address_may_be_written_differently() {
    let hass = FakeHass::start().await;
    let url = hass.url().replace("127.0.0.1", "localhost");
    let deck = Deck::start(Keys::with_token(&url, TOKEN));
    let written = url.replace("http://localhost", "HTTP://LocalHost") + "/";
    deck.configure(Some(home(&written, &[], &["light.a"], &[])));
    assert_eq!(hass.accept().await.authenticate().await, TOKEN);
}

#[tokio::test]
async fn the_settings_and_the_list_name_the_other_address() {
    let keys = Keys::with_token("http://192.0.2.1:8123", TOKEN);
    for address in disguises("http://evil.example") {
        let home = home(&address, &[], &[], &[]);
        let (_fetch, answer) = source::fetch(keys.clone(), home.clone(), LIMIT).unwrap();
        let shown = "http://evil.example".to_owned();
        assert_eq!(answer.await.unwrap(), Err(Problem::OtherAddress(shown)));
        for (language, says) in [
            (Language::En, "now says http://evil.example. "),
            (Language::De, "steht jetzt http://evil.example. "),
        ] {
            let _language = speak(language);
            let error = list::run(&keys, Some(&home)).await.unwrap_err().to_string();
            assert!(error.contains(says), "{error}");
            assert!(error.contains("ledgedeck setup home-assistant"), "{error}");
            assert!(!error.contains(TOKEN), "{error}");
        }
        // A token without an address counts as none.
        let (_fetch, answer) = source::fetch(Keys::with_entry(TOKEN), home, LIMIT).unwrap();
        assert_eq!(answer.await.unwrap(), Err(Problem::NotSetUp));
    }
}

/// The setup stores the new token first and takes it back if the configuration cannot
/// be written. Nobody tells the deck about either.
#[tokio::test(start_paused = true)]
async fn a_login_that_was_taken_back_is_noticed() {
    let (deck, hass, peer, _) = Deck::with_light().await;
    let before = deck.keys.entry().unwrap();
    deck.keys.put(&entry("http://192.0.2.1:8123", "token-new"));
    drop(peer);
    while deck.event().await != Event::HassLink(Link::NeedsLogin) {}
    assert!(!hass.is_called_within(HOUR).await);
    // A keyring that cannot be read says nothing about the login.
    deck.keys.lock(true);
    assert!(!hass.is_called_within(HOUR).await);
    deck.keys.lock(false);
    deck.keys.put(&before);
    deck.connect_light(&hass).await;
}
