use std::cell::RefCell;
use std::io;
use std::time::Duration;

use ledgedeck::hass::{EntityState, HassCmd, Input};
use ledgedeck::i18n::{Language, speak};
use ledgedeck::state::{Event, Integration, Link, NoLogin};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::time::{Instant, sleep, timeout};

use crate::fake::{Deck, FakeHass, Keys, TOKEN, entry, home};

const SECOND: Duration = Duration::from_secs(1);
const HOUR: Duration = Duration::from_secs(3600);

/// `light.a` as [`Deck::with_light`] describes it, with other values.
fn light(on: Option<bool>, brightness: Option<u8>) -> Event {
    Event::Entity(EntityState::Light {
        id: "light.a".into(),
        name: "light.a".into(),
        on,
        brightness,
        dimmable: true,
    })
}

fn sensor(id: &str, name: &str, value: Option<&str>) -> Event {
    Event::Entity(EntityState::Sensor {
        id: id.into(),
        name: name.into(),
        value: value.map(str::to_owned),
        unit: None,
    })
}

fn toggle(seen: bool) -> HassCmd {
    HassCmd::ToggleLight {
        id: "light.a".into(),
        seen,
    }
}

fn dim(percent: u8) -> HassCmd {
    HassCmd::Dim("light.a".into(), percent)
}

#[tokio::test(start_paused = true)]
async fn everything_configured_is_reported_once_and_in_order() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(
        &hass,
        &["climate.a"],
        &["light.a"],
        &["sensor.gone", "sensor.a", "sensor.kein name"],
    );
    let mut peer = hass.accept().await;
    assert_eq!(peer.path, "/api/websocket");
    assert_eq!(peer.authenticate().await, TOKEN);
    assert_eq!(deck.link().await, Link::Connecting);
    let states = json!({
        "sensor.a": { "s": "21.4", "a": { "friendly_name": "Flur" } },
        "light.a": { "s": "off", "a": { "supported_color_modes": ["hs"] } },
        "climate.a": { "s": "unavailable", "a": {} },
    });
    let (_, asked) = peer.subscribe(states).await;
    // Home Assistant would refuse all of them because of an impossible name.
    assert_eq!(
        asked,
        json!(["climate.a", "light.a", "sensor.gone", "sensor.a"])
    );

    let first = deck.event().await;
    assert!(
        matches!(&first, Event::Entity(EntityState::Climate { id, on: None, .. }) if id == "climate.a"),
        "{first:?}"
    );
    assert_eq!(deck.event().await, light(Some(false), None));
    assert_eq!(
        deck.event().await,
        sensor("sensor.gone", "sensor.gone", None)
    );
    assert_eq!(deck.event().await, sensor("sensor.a", "Flur", Some("21.4")));
    assert_eq!(
        deck.event().await,
        sensor("sensor.kein name", "sensor.kein name", None)
    );
    assert_eq!(deck.link().await, Link::Online);
    peer.idle(62 * SECOND).await;
    assert!(deck.is_unchanged_for(SECOND).await);
}

#[tokio::test(start_paused = true)]
async fn a_path_in_the_address_is_kept() {
    let hass = FakeHass::start().await;
    let url = format!("{}/ha", hass.url());
    let deck = Deck::start(Keys::with_token(&url, TOKEN));
    deck.configure(Some(home(&format!("{url}/"), &[], &[], &[])));
    assert_eq!(hass.accept().await.path, "/ha/api/websocket");
}

/// Without names Home Assistant would send every entity it has.
#[tokio::test(start_paused = true)]
async fn without_devices_nothing_is_subscribed() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &[], &[], &["sensor.kein name"]);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    assert_eq!(deck.link().await, Link::Connecting);
    assert_eq!(
        deck.event().await,
        sensor("sensor.kein name", "sensor.kein name", None)
    );
    assert_eq!(deck.link().await, Link::Online);
    peer.idle(62 * SECOND).await;
}

#[tokio::test(start_paused = true)]
async fn only_changes_are_reported() {
    let (deck, _hass, mut peer, subscription) = Deck::with_light().await;
    let change = |diff: Value| json!({ "c": { "light.a": diff } });
    let dimmed = change(json!({ "+": { "a": { "brightness": 255 }, "lu": 1.5 } }));
    peer.event(&subscription, dimmed).await;
    assert_eq!(deck.event().await, light(Some(true), Some(100)));
    let off = change(json!({ "+": { "s": "off", "a": { "brightness": null } } }));
    peer.event(&subscription, off).await;
    assert_eq!(deck.event().await, light(Some(false), None));
    let same = change(json!({ "+": { "lu": 2.5, "a": { "effect": "x" } } }));
    peer.event(&subscription, same).await;
    // Not ours.
    peer.event(&json!(99), json!({ "r": ["light.a"] })).await;
    assert!(deck.is_unchanged_for(SECOND).await);

    peer.event(&subscription, json!({ "r": ["light.a"] })).await;
    assert!(matches!(
        deck.event().await,
        Event::Entity(EntityState::Light { on: None, .. })
    ));
}

#[tokio::test(start_paused = true)]
async fn without_an_address_the_deck_is_offline_and_silent() {
    let deck = Deck::start(Keys::with_token("http://ha", TOKEN));
    deck.command(toggle(true));
    assert!(deck.is_unchanged_for(HOUR).await);
    deck.configure(None);
    assert_eq!(deck.link().await, Link::Offline);
    deck.command(toggle(true));
    let mut unfinished = home("", &[], &["light.a"], &[]);
    unfinished.url = None;
    deck.configure(Some(unfinished));
    deck.configure(None);
    assert!(deck.is_unchanged_for(HOUR).await);
}

#[tokio::test(start_paused = true)]
async fn a_rejected_token_is_not_tried_again() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &[], &["light.a"], &[]);
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    assert_eq!(deck.link().await, Link::Connecting);
    assert_eq!(deck.link().await, Link::NeedsLogin);
    assert!(!hass.is_called_within(24 * HOUR).await);
    deck.command(toggle(true));
    // Other devices do not make the token valid.
    deck.configure(Some(home(&hass.url(), &[], &["light.b"], &[])));
    assert!(!hass.is_called_within(24 * HOUR).await);
    assert!(deck.is_unchanged_for(SECOND).await);

    deck.keys.put(&entry(&hass.url(), "token-new"));
    deck.input(Input::NewLogin(hass.url()));
    let mut peer = hass.accept().await;
    assert_eq!(peer.authenticate().await, "token-new");
    let (_, asked) = peer.subscribe(json!({})).await;
    assert_eq!(asked, json!(["light.b"]));
}

#[tokio::test(start_paused = true)]
async fn without_a_token_there_is_no_attempt() {
    let hass = FakeHass::start().await;
    let deck = Deck::start(Keys::default());
    deck.configure(Some(home(&hass.url(), &[], &[], &[])));
    assert_eq!(deck.link().await, Link::NeedsLogin);
    assert!(!hass.is_called_within(HOUR).await);
    deck.keys.put(&entry(&hass.url(), TOKEN));
    deck.input(Input::NewLogin(hass.url()));
    assert_eq!(hass.accept().await.authenticate().await, TOKEN);
}

/// The setup may be the first to say where Home Assistant is.
#[tokio::test(start_paused = true)]
async fn the_setup_connects_a_deck_without_an_address() {
    let hass = FakeHass::start().await;
    let deck = Deck::start(Keys::with_token(&hass.url(), TOKEN));
    deck.configure(None);
    assert_eq!(deck.link().await, Link::Offline);
    deck.input(Input::NewLogin(hass.url()));
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    assert_eq!(deck.link().await, Link::Connecting);
    assert_eq!(deck.link().await, Link::Online);
    // The same address from the configuration changes nothing.
    deck.configure(Some(home(&hass.url(), &[], &[], &[])));
    peer.idle(62 * SECOND).await;
    assert!(deck.is_unchanged_for(SECOND).await);
}

#[tokio::test(start_paused = true)]
async fn a_locked_keyring_is_tried_again() {
    let hass = FakeHass::start().await;
    let deck = Deck::start(Keys::with_token(&hass.url(), TOKEN));
    deck.keys.lock(true);
    deck.configure(Some(home(&hass.url(), &[], &[], &[])));
    assert_eq!(deck.link().await, Link::Offline);
    assert!(!hass.is_called_within(HOUR).await);
    deck.keys.lock(false);
    assert_eq!(hass.accept().await.authenticate().await, TOKEN);
}

/// Everything that can go wrong apart from the token.
#[tokio::test(start_paused = true)]
async fn failed_attempts_have_growing_pauses() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &[], &["light.a"], &[]);
    let mut begin = Instant::now();
    let mut pauses = Vec::new();
    for attempt in 0..7 {
        match attempt {
            0 => drop(hass.accept_raw().await),
            1 => hass.accept_http(502).await,
            _ => {
                let mut stream = hass.accept_raw().await;
                stream.write_all(b"SSH-2.0-OpenSSH\r\n").await.unwrap();
            }
        }
        pauses.push(begin.elapsed().as_secs());
        begin = Instant::now();
    }
    assert_eq!(pauses, [0, 1, 2, 4, 8, 16, 30]);
    assert_eq!(deck.link().await, Link::Offline);
    assert!(deck.is_unchanged_for(Duration::from_millis(1)).await);

    // A connection that lasts starts over.
    let (mut peer, _) = deck.connect_light(&hass).await;
    peer.idle(31 * SECOND).await;
    drop(peer);
    let begin = Instant::now();
    hass.accept().await;
    assert_eq!(begin.elapsed().as_secs(), 1);
}

/// Such as one that does not survive the first message.
#[tokio::test(start_paused = true)]
async fn connections_that_do_not_last_have_growing_pauses_as_well() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &[], &["light.a"], &[]);
    let mut pauses = Vec::new();
    let mut lost = Instant::now();
    for lasted in [0, 29, 0, 0, 31, 0] {
        let (mut peer, _) = deck.connect_light(&hass).await;
        pauses.push(lost.elapsed().as_secs());
        peer.idle(lasted * SECOND).await;
        drop(peer);
        lost = Instant::now();
    }
    assert_eq!(pauses, [0, 1, 2, 4, 8, 1]);
}

#[tokio::test(start_paused = true)]
async fn a_silent_server_is_given_up_at_every_step() {
    for step in 0..4 {
        let hass = FakeHass::start().await;
        let deck = Deck::with(&hass, &[], &["light.a"], &[]);
        let begin = Instant::now();
        let stream = hass.accept_raw().await;
        let _open = if step == 0 {
            (Some(stream), None)
        } else {
            drop(stream);
            let mut peer = hass.accept().await;
            match step {
                1 => {}
                2 => {
                    peer.token().await;
                }
                _ => {
                    peer.authenticate().await;
                    let request = peer.expect("subscribe_entities").await;
                    peer.result(&request["id"], Value::Null).await;
                }
            }
            (None, Some(peer))
        };
        assert!(hass.is_called_within(HOUR).await, "{step}");
        assert!(begin.elapsed() < 15 * SECOND, "{step}");
        assert!(matches!(
            deck.link().await,
            Link::Offline | Link::Connecting
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn a_refused_subscription_is_tried_again() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &[], &["light.a"], &[]);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    let request = peer.expect("subscribe_entities").await;
    peer.refuse(&request["id"], "unknown_command", "Unknown command.")
        .await;
    assert_eq!(deck.link().await, Link::Connecting);
    assert_eq!(deck.link().await, Link::Offline);
    hass.accept().await.authenticate().await;
}

#[tokio::test(start_paused = true)]
async fn a_lost_connection_shows_at_once_and_commands_are_not_made_up() {
    let (deck, hass, peer, _) = Deck::with_light().await;
    let begin = Instant::now();
    drop(peer);
    assert_eq!(deck.link().await, Link::Offline);
    assert_eq!(begin.elapsed(), Duration::ZERO);
    deck.command(toggle(true));
    deck.command(dim(30));

    let mut peer = hass.accept().await;
    peer.authenticate().await;
    deck.command(dim(20));
    let state = json!({ "s": "on", "a": { "brightness": 128, "supported_color_modes": ["hs"] } });
    peer.subscribe(json!({ "light.a": state })).await;
    assert_eq!(deck.link().await, Link::Connecting);
    // The same state as before counts as news.
    assert_eq!(deck.event().await, light(Some(true), Some(50)));
    assert_eq!(deck.link().await, Link::Online);
    peer.idle(62 * SECOND).await;
}

#[tokio::test(start_paused = true)]
async fn a_ping_without_an_answer_ends_the_connection() {
    let (deck, hass, mut peer, subscription) = Deck::with_light().await;
    let begin = Instant::now();
    peer.expect("ping").await;
    assert_eq!(begin.elapsed().as_secs(), 10);
    // Another message is no answer.
    sleep(4 * SECOND).await;
    peer.event(&subscription, json!({})).await;
    assert_eq!(deck.link().await, Link::Offline);
    assert_eq!(begin.elapsed().as_secs(), 15);
    // Commands that have not got through must not do so later.
    assert!(peer.is_reset().await);
    deck.connect_light(&hass).await;
}

#[tokio::test(start_paused = true)]
async fn an_idle_connection_stays_online() {
    let (deck, _hass, mut peer, subscription) = Deck::with_light().await;
    let pings = peer.idle(605 * SECOND).await;
    assert_eq!(pings, 60);
    // Any message postpones the ping.
    let begin = Instant::now();
    for _ in 0..5 {
        sleep(4 * SECOND).await;
        peer.event(&subscription, json!({})).await;
    }
    peer.expect("ping").await;
    assert_eq!(begin.elapsed().as_secs(), 30);
    assert!(deck.is_unchanged_for(SECOND).await);
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_message_ends_the_connection() {
    let (deck, _hass, mut peer, _) = Deck::with_light().await;
    peer.send_text("{".to_owned()).await;
    assert_eq!(deck.link().await, Link::Offline);
}

/// In real time, because so much data takes a while.
#[tokio::test]
async fn messages_have_at_most_eight_mebibytes() {
    let (deck, _hass, mut peer, subscription) = Deck::with_light().await;
    let text = |length: usize| format!("\"{}\"", "x".repeat(length - 2));
    peer.send_text(text(8 * 1024 * 1024)).await;
    peer.event(
        &subscription,
        json!({ "c": { "light.a": { "+": { "s": "off" } } } }),
    )
    .await;
    assert_eq!(deck.event().await, light(Some(false), None));
    peer.send_text(text(8 * 1024 * 1024 + 1)).await;
    assert_eq!(deck.link().await, Link::Offline);

    let (deck, _hass, mut peer, _) = Deck::with_light().await;
    let half = "x".repeat(5 * 1024 * 1024);
    peer.send_in_two(&format!("\"{half}"), &format!("{half}\""))
        .await;
    // Before the missing answer to a ping would have the same effect.
    let lost = timeout(5 * SECOND, deck.link()).await;
    assert_eq!(lost, Ok(Link::Offline));
}

#[tokio::test(start_paused = true)]
async fn toggling_twice_does_not_flip_back() {
    let (deck, _hass, mut peer, subscription) = Deck::with_light().await;
    deck.command(toggle(true));
    deck.command(toggle(true));
    for _ in 0..2 {
        let (id, name, data) = peer.call().await;
        assert_eq!((name.as_str(), data), ("light.turn_off light.a", json!({})));
        peer.result(&id, json!({ "context": {} })).await;
    }
    // Nothing is shown before Home Assistant has confirmed it.
    assert!(deck.is_unchanged_for(5 * SECOND).await);
    let off = json!({ "c": { "light.a": { "+": { "s": "off" }, "-": { "a": ["brightness"] } } } });
    peer.event(&subscription, off).await;
    assert_eq!(deck.event().await, light(Some(false), None));
    deck.command(toggle(false));
    assert_eq!(peer.call().await.1, "light.turn_on light.a");
}

/// The light has changed between the touch and the command.
#[tokio::test(start_paused = true)]
async fn an_outdated_tap_is_dropped_and_keeps_the_dimming() {
    let (deck, _hass, mut peer, _) = Deck::with_light().await;
    deck.command(dim(30));
    deck.command(dim(20));
    deck.command(toggle(false));
    assert_eq!(peer.call().await.2, json!({ "brightness_pct": 30 }));
    assert_eq!(peer.call().await.2, json!({ "brightness_pct": 20 }));
    peer.idle(62 * SECOND).await;
}

#[tokio::test(start_paused = true)]
async fn commands_for_unknown_devices_and_states_are_dropped() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &["climate.a"], &["light.a"], &["sensor.a"]);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    peer.subscribe(json!({ "light.a": { "s": "unavailable", "a": {} } }))
        .await;
    while deck.event().await != Event::HassLink(Link::Online) {}
    for command in [
        toggle(true),
        toggle(false),
        dim(50),
        HassCmd::ToggleLight {
            id: "light.other".into(),
            seen: true,
        },
        HassCmd::ToggleLight {
            id: "sensor.a".into(),
            seen: true,
        },
        HassCmd::SetTarget("climate.a".into(), 20.0),
        HassCmd::SwitchClimate("climate.a".into(), true),
    ] {
        deck.command(command);
    }
    peer.idle(62 * SECOND).await;
}

#[tokio::test(start_paused = true)]
async fn climate_commands_arrive() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &["climate.a"], &[], &[]);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    let attributes = json!({ "temperature": 21, "supported_features": 385 });
    peer.subscribe(json!({ "climate.a": { "s": "heat", "a": attributes } }))
        .await;
    while deck.event().await != Event::HassLink(Link::Online) {}
    deck.command(HassCmd::SetTarget("climate.a".into(), 21.7));
    let (_, name, data) = peer.call().await;
    assert_eq!(name, "climate.set_temperature climate.a");
    assert_eq!(data, json!({ "temperature": 21.5 }));
    deck.command(HassCmd::SwitchClimate("climate.a".into(), false));
    assert_eq!(peer.call().await.1, "climate.turn_off climate.a");
}

#[tokio::test(start_paused = true)]
async fn after_a_failure_the_confirmed_state_comes_again() {
    let (deck, _hass, mut peer, _) = Deck::with_light().await;
    deck.command(dim(80));
    let (id, ..) = peer.call().await;
    peer.refuse(&id, "home_assistant_error", "Not reachable")
        .await;
    assert_eq!(deck.event().await, light(Some(true), Some(50)));
    // Only once, and the connection is still good.
    peer.refuse(&id, "home_assistant_error", "Not reachable")
        .await;
    peer.idle(62 * SECOND).await;
    assert!(deck.is_unchanged_for(SECOND).await);
}

#[tokio::test(start_paused = true)]
async fn a_swipe_sends_five_values_a_second_and_the_last() {
    let (deck, _hass, mut peer, _) = Deck::with_light().await;
    let begin = Instant::now();
    let swipe = async {
        for step in 0..20 {
            deck.command(dim(10 + step));
            sleep(Duration::from_millis(50)).await;
        }
    };
    let receive = async {
        let mut calls = Vec::new();
        while calls.last().is_none_or(|&(_, percent)| percent != 29) {
            let (_, name, data) = peer.call().await;
            assert_eq!(name, "light.turn_on light.a");
            let percent = data["brightness_pct"].as_u64().unwrap();
            calls.push((begin.elapsed().as_millis(), percent));
        }
        calls
    };
    let ((), calls) = tokio::join!(swipe, receive);
    assert!(calls.len() <= 6, "{calls:?}");
    assert_eq!(calls[0].1, 10);
    assert!(
        calls.is_sorted_by(|a, b| a.0 + 200 <= b.0 + 1 && a.1 < b.1),
        "{calls:?}"
    );
    assert!(calls.last().unwrap().0 <= 1200, "{calls:?}");
    peer.idle(62 * SECOND).await;
}

#[tokio::test(start_paused = true)]
async fn no_late_dimming_after_switching() {
    let (deck, _hass, mut peer, _) = Deck::with_light().await;
    deck.command(dim(30));
    deck.command(dim(20));
    deck.command(toggle(true));
    assert_eq!(peer.call().await.2, json!({ "brightness_pct": 30 }));
    assert_eq!(peer.call().await.1, "light.turn_off light.a");
    peer.idle(62 * SECOND).await;
}

#[tokio::test(start_paused = true)]
async fn a_waiting_dimming_does_not_survive_the_connection() {
    let (deck, hass, mut peer, _) = Deck::with_light().await;
    deck.command(dim(30));
    deck.command(dim(20));
    assert_eq!(peer.call().await.2, json!({ "brightness_pct": 30 }));
    drop(peer);
    let (mut peer, _) = deck.connect_light(&hass).await;
    peer.idle(62 * SECOND).await;
}

#[tokio::test(start_paused = true)]
async fn a_new_configuration_applies_at_once() {
    let (deck, hass, mut peer, _) = Deck::with_light().await;
    deck.configure(Some(home(&hass.url(), &[], &["light.a"], &[])));
    peer.idle(62 * SECOND).await;
    assert!(deck.is_unchanged_for(SECOND).await);

    deck.configure(Some(home(&hass.url(), &[], &["light.b"], &[])));
    assert_eq!(deck.link().await, Link::Offline);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    assert_eq!(peer.subscribe(json!({})).await.1, json!(["light.b"]));
    while deck.event().await != Event::HassLink(Link::Online) {}

    let elsewhere = FakeHass::start().await;
    // In this order, as the setup does it.
    deck.keys.put(&entry(&elsewhere.url(), TOKEN));
    deck.configure(Some(home(&elsewhere.url(), &[], &["light.b"], &[])));
    assert_eq!(deck.link().await, Link::Offline);
    elsewhere.accept().await.authenticate().await;
    assert!(peer.is_closed().await);

    deck.configure(None);
    while deck.event().await != Event::HassLink(Link::Offline) {}
    assert!(deck.is_unchanged_for(HOUR).await);
}

/// Also if the deck has started with names.
#[tokio::test(start_paused = true)]
async fn names_from_the_beginning_make_no_difference() {
    let hass = FakeHass::start().await;
    let deck = Deck::start(Keys::with_token(&hass.url(), TOKEN));
    let mut named = home(&hass.url(), &[], &["light.a"], &[]);
    named.names.insert("light.a".into(), "Esstisch".into());
    deck.configure(Some(named.clone()));
    let (mut peer, _) = deck.connect_light(&hass).await;
    deck.configure(Some(named.clone()));
    named.names.clear();
    deck.configure(Some(named));
    peer.idle(62 * SECOND).await;
    assert!(deck.is_unchanged_for(SECOND).await);
}

/// Names are for the deck alone. A new connection would turn it grey.
#[tokio::test(start_paused = true)]
async fn new_names_do_not_disturb_the_connection() {
    let (deck, hass, mut peer, _) = Deck::with_light().await;
    let named = |name: &str| {
        let mut home = home(&hass.url(), &[], &["light.a"], &[]);
        home.names.insert("light.a".into(), name.into());
        home
    };
    for name in ["Esstisch", "Decke"] {
        deck.configure(Some(named(name)));
        assert!(deck.is_unchanged_for(SECOND).await);
        assert!(!hass.is_called_within(SECOND).await);
    }
    peer.idle(62 * SECOND).await;
    deck.command(toggle(true));
    assert_eq!(peer.call().await.1, "light.turn_off light.a");

    // Together with another device it is a change like any other.
    let mut both = named("Decke");
    both.entities.push("light.b".into());
    deck.configure(Some(both));
    assert_eq!(deck.link().await, Link::Offline);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    let asked = peer.subscribe(json!({})).await.1;
    assert_eq!(asked, json!(["light.a", "light.b"]));
}

/// A new connection would turn the deck grey for nothing.
#[tokio::test(start_paused = true)]
async fn a_new_order_does_not_disturb_the_connection() {
    let hass = FakeHass::start().await;
    let deck = Deck::with(&hass, &[], &["light.a", "light.b"], &["sensor.a"]);
    let (mut peer, subscription) = deck.connect_light(&hass).await;
    let mut home = home(&hass.url(), &[], &["light.a", "light.b"], &["sensor.a"]);
    home.entities.reverse();
    deck.configure(Some(home.clone()));
    assert!(deck.is_unchanged_for(SECOND).await);
    assert!(!hass.is_called_within(SECOND).await);
    // News and commands go on as before.
    let off = json!({ "+": { "s": "off", "a": { "brightness": null } } });
    let news = json!({ "c": { "light.a": off } });
    peer.event(&subscription, news).await;
    assert_eq!(deck.event().await, light(Some(false), None));
    deck.command(toggle(false));
    assert_eq!(peer.call().await.1, "light.turn_on light.a");

    // One device less is a change, and the new order goes along with it.
    home.entities.pop();
    deck.configure(Some(home));
    assert_eq!(deck.link().await, Link::Offline);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    let asked = peer.subscribe(json!({})).await.1;
    assert_eq!(asked, json!(["sensor.a", "light.b"]));
}

/// After the backend has hung, what it knew may be long over.
#[tokio::test(start_paused = true)]
async fn a_refresh_asks_home_assistant_for_everything_again() {
    let (deck, hass, mut peer, _) = Deck::with_light().await;
    deck.input(Input::Refresh);
    while deck.event().await != Event::Anew(Integration::Hass) {}
    assert!(peer.is_closed().await);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    let state = json!({ "s": "on", "a": { "brightness": 128, "supported_color_modes": ["hs"] } });
    peer.subscribe(json!({ "light.a": state })).await;
    // The same as before, and yet all of it.
    assert_eq!(deck.link().await, Link::Connecting);
    assert_eq!(deck.event().await, light(Some(true), Some(50)));
    assert_eq!(deck.link().await, Link::Online);
}

#[tokio::test(start_paused = true)]
async fn a_refresh_without_a_connection_repeats_the_link() {
    let hass = FakeHass::start().await;
    let deck = Deck::start(Keys::default());
    deck.input(Input::Refresh);
    assert_eq!(deck.event().await, Event::Anew(Integration::Hass));
    for (home, expected) in [
        (None, Link::Offline),
        (
            Some(home(&hass.url(), &[], &["light.a"], &[])),
            Link::NeedsLogin,
        ),
    ] {
        deck.configure(home);
        while deck.link().await != expected {}
        deck.input(Input::Refresh);
        while deck.event().await != Event::Anew(Integration::Hass) {}
        assert_eq!(deck.link().await, expected);
        if expected == Link::NeedsLogin {
            assert_eq!(deck.event().await, Event::HassNoLogin(NoLogin::Missing));
        }
        assert!(deck.is_unchanged_for(SECOND).await);
    }
    // It has not tried again without a token.
    assert!(!hass.is_called_within(HOUR).await);
}

/// It has waited behind a hanging backend.
#[tokio::test(start_paused = true)]
async fn a_late_command_is_dropped() {
    let (deck, _hass, mut peer, _) = Deck::with_light().await;
    let given = Instant::now();
    peer.idle(3 * SECOND).await;
    deck.input(Input::Command(toggle(true), given));
    peer.idle(3 * SECOND).await;
    deck.command(toggle(true));
    assert_eq!(peer.call().await.1, "light.turn_off light.a");
}

thread_local! {
    static LOG: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

struct ThreadLog;

impl io::Write for ThreadLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| io::Write::write(log, bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn the_log_names_reasons_once_and_never_the_token() {
    let _german = speak(Language::De);
    // Global, because `tracing` remembers for all threads that nobody listens.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(|| ThreadLog)
        .init();

    let (deck, hass, mut peer, _) = Deck::with_light().await;
    deck.command(toggle(true));
    let (id, ..) = peer.call().await;
    peer.refuse(&id, "not_found", "Service\n light.turn_off not found")
        .await;
    assert_eq!(deck.event().await, light(Some(true), Some(50)));
    // After a connection that has lasted, everything is news again.
    for lasted in [0, 31] {
        peer.idle(lasted * SECOND).await;
        drop(peer);
        for _ in 0..3 {
            drop(hass.accept_raw().await);
        }
        (peer, _) = deck.connect_light(&hass).await;
    }
    drop(peer);
    // A connection that breaks at once is nothing new.
    for _ in 0..3 {
        drop(deck.connect_light(&hass).await);
    }
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    while deck.event().await != Event::HassLink(Link::NeedsLogin) {}

    // Entered for the first one, and the devices of the other one change nothing.
    deck.input(Input::NewLogin("http://127.0.0.1:9".into()));
    while deck.event().await != Event::HassNoLogin(NoLogin::OtherAddress) {}
    deck.configure(Some(home("http://127.0.0.1:9", &[], &["light.b"], &[])));
    assert!(deck.is_unchanged_for(HOUR).await);
    // Without an address.
    deck.keys.put("token-bare");
    deck.input(Input::NewLogin(hass.url()));
    assert_eq!(deck.link().await, Link::NeedsLogin);

    let text = String::from_utf8(LOG.take()).unwrap();
    assert!(!text.contains("token-"), "{text}");
    assert!(text.contains("not_found"), "{text}");
    assert!(text.contains("Service light.turn_off not found"), "{text}");
    assert_eq!(
        text.matches("Mit Home Assistant verbunden").count(),
        2,
        "{text}"
    );
    assert_eq!(text.matches("lehnt das Token ab").count(), 1, "{text}");
    assert_eq!(text.matches("einer anderen Adresse").count(), 1, "{text}");
    assert!(
        text.contains("nicht an http://127.0.0.1:9 gesendet"),
        "{text}"
    );
    assert_eq!(text.matches("Token für Home Assistant fehlt").count(), 1);
    assert_eq!(text.matches("setup home-assistant").count(), 3, "{text}");
    assert_eq!(text.matches("hat die Verbindung beendet").count(), 2);
    assert_eq!(text.matches("kein Home Assistant").count(), 2, "{text}");
    assert_eq!(text.lines().count(), 10, "{text}");
}
