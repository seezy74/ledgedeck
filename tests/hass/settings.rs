//! How the settings window asks for the devices.

use std::time::Duration;

use ledgedeck::settings::home::source::{LIMIT, Problem, fetch};
use serde_json::json;

use crate::fake::{FakeHass, Keys, TOKEN, home};

#[tokio::test]
async fn the_devices_come_from_another_thread() {
    let hass = FakeHass::start().await;
    let home = home(&hass.url(), &[], &[], &[]);
    let (_fetch, answer) = fetch(Keys::with_token(&hass.url(), TOKEN), home, LIMIT).unwrap();
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    let request = peer.expect("get_states").await;
    let states = json!([{ "entity_id": "light.a", "attributes": {} }]);
    peer.result(&request["id"], states).await;
    for _ in 0..3 {
        // Whatever it asks for besides, this user may not know it.
        let request = peer.next().await;
        assert_ne!(request["type"], "call_service");
        peer.refuse(&request["id"], "unauthorized", "").await;
    }
    let list = answer.await.unwrap().unwrap();
    assert_eq!(list.available[0].id, "light.a");
    assert!(!list.is_complete);
    assert!(peer.is_closed().await);
}

#[tokio::test]
async fn closing_the_window_ends_the_connection() {
    let hass = FakeHass::start().await;
    let home = home(&hass.url(), &[], &[], &[]);
    let (fetch, answer) = fetch(Keys::with_token(&hass.url(), TOKEN), home, LIMIT).unwrap();
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    peer.expect("get_states").await;
    drop(fetch);
    let closed = tokio::time::timeout(Duration::from_secs(5), peer.is_closed());
    assert!(closed.await.unwrap());
    answer.await.unwrap_err();
}

#[tokio::test]
async fn silence_has_an_end() {
    let hass = FakeHass::start().await;
    let home = home(&hass.url(), &[], &[], &[]);
    let limit = Duration::from_millis(200);
    let (_fetch, answer) = fetch(Keys::with_token(&hass.url(), TOKEN), home, limit).unwrap();
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    peer.expect("get_states").await;
    assert_eq!(answer.await.unwrap(), Err(Problem::Unreachable));
}

#[tokio::test]
async fn a_rejected_token_is_tried_only_once() {
    let hass = FakeHass::start().await;
    let home = home(&hass.url(), &[], &[], &[]);
    let (_fetch, answer) =
        fetch(Keys::with_token(&hass.url(), TOKEN), home.clone(), LIMIT).unwrap();
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    assert_eq!(answer.await.unwrap(), Err(Problem::TokenRejected));
    assert!(!hass.is_called_within(Duration::from_millis(300)).await);

    // Without a token nobody is asked at all.
    let (_fetch, answer) = fetch(Keys::default(), home, LIMIT).unwrap();
    assert_eq!(answer.await.unwrap(), Err(Problem::NotSetUp));
    assert!(!hass.is_called_within(Duration::from_millis(300)).await);
}
