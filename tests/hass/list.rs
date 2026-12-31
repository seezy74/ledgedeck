use std::time::Duration;

use ledgedeck::hass::list::{self, List, Listed};
use ledgedeck::hass::{Kind, connection};
use ledgedeck::i18n::{Language, speak};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::fake::{FakeHass, Keys, Peer, TOKEN, home};

fn start(hass: &FakeHass) -> JoinHandle<anyhow::Result<String>> {
    let home = home(&hass.url(), &[], &[], &[]);
    let keys = Keys::with_token(&hass.url(), TOKEN);
    tokio::spawn(async move { list::run(&keys, Some(&home)).await })
}

async fn states(peer: &mut Peer) {
    let state = |id: &str, name: &str| json!({ "entity_id": id, "state": "x", "attributes": { "friendly_name": name } });
    let request = peer.expect("get_states").await;
    let states = json!([
        state("light.stehlampe", "Stehlampe"),
        state("light.decke", "Decke"),
        state("light.yaml", "Aus YAML"),
        state("light.hidden", "Versteckt"),
        state("light.bad", "Bad"),
        state("climate.bad", "Heizung\u{1b}[2J"),
        state("sensor.text", "Text ohne Einheit"),
        state("switch.other", "Schalter"),
        { "entity_id": "sensor.nameless", "state": "1", "attributes": {} },
        { "state": "broken" },
    ]);
    peer.result(&request["id"], states).await;
}

/// The three registries, or a refusal for each `None`.
async fn registries(peer: &mut Peer, answers: [Option<Value>; 3]) {
    let kinds = [
        "config/area_registry/list",
        "config/device_registry/list",
        "config/entity_registry/list_for_display",
    ];
    for (kind, answer) in kinds.into_iter().zip(answers) {
        let request = peer.expect(kind).await;
        match answer {
            Some(answer) => peer.result(&request["id"], answer).await,
            None => {
                peer.refuse(&request["id"], "unauthorized", "Unauthorized")
                    .await
            }
        }
    }
}

fn areas() -> Value {
    json!([
        { "area_id": "wohnen", "name": "Wohnzimmer" },
        { "area_id": "bad", "name": "bad" },
    ])
}

fn devices() -> Value {
    json!([
        { "id": "d1", "area_id": "wohnen" },
        { "id": "d2", "area_id": null, "parent_device_id": "d1" },
        { "id": "d3", "area_id": null },
    ])
}

fn entities() -> Value {
    json!({ "entity_categories": {}, "entities": [
        { "ei": "light.stehlampe", "di": "d1" },
        { "ei": "light.decke", "di": "d2" },
        { "ei": "light.hidden", "hb": true, "di": "d1" },
        // Its own area counts more than that of the device.
        { "ei": "light.bad", "ai": "bad", "di": "d1" },
        { "ei": "climate.bad", "ai": "bad" },
        { "ei": "sensor.text", "di": "d3" },
    ] })
}

#[tokio::test(start_paused = true)]
async fn the_table_is_grouped_and_sorted() {
    let german = "\
Lichter (light)
  Entity-ID        Name       Bereich
  light.bad        Bad        bad
  light.decke      Decke      Wohnzimmer
  light.stehlampe  Stehlampe  Wohnzimmer
  light.yaml       Aus YAML   –

Klima (climate)
  Entity-ID    Name        Bereich
  climate.bad  Heizung[2J  bad

Sensoren (sensor)
  Entity-ID        Name               Bereich
  sensor.nameless  sensor.nameless    –
  sensor.text      Text ohne Einheit  –
";
    let english = "\
Lights (light)
  Entity ID        Name       Area
  light.bad        Bad        bad
  light.decke      Decke      Wohnzimmer
  light.stehlampe  Stehlampe  Wohnzimmer
  light.yaml       Aus YAML   –

Climate (climate)
  Entity ID    Name        Area
  climate.bad  Heizung[2J  bad

Sensors (sensor)
  Entity ID        Name               Area
  sensor.nameless  sensor.nameless    –
  sensor.text      Text ohne Einheit  –
";
    for (language, expected) in [(Language::De, german), (Language::En, english)] {
        let _language = speak(language);
        assert_eq!(table().await, expected);
    }
}

async fn table() -> String {
    let hass = FakeHass::start().await;
    let running = start(&hass);
    let mut peer = hass.accept().await;
    assert_eq!(peer.authenticate().await, TOKEN);
    states(&mut peer).await;
    registries(
        &mut peer,
        [Some(areas()), Some(devices()), Some(entities())],
    )
    .await;
    assert!(peer.is_closed().await);
    running.await.unwrap().unwrap()
}

#[tokio::test(start_paused = true)]
async fn refused_registries_only_cost_the_area() {
    let _german = speak(Language::De);
    for answers in [
        [None, None, None],
        [Some(areas()), Some(devices()), None],
        [None, Some(devices()), Some(entities())],
    ] {
        let hass = FakeHass::start().await;
        let running = start(&hass);
        let mut peer = hass.accept().await;
        peer.authenticate().await;
        states(&mut peer).await;
        registries(&mut peer, answers).await;
        let table = running.await.unwrap().unwrap();
        assert!(table.contains("light.stehlampe  Stehlampe  –"), "{table}");
        assert!(table.contains("Hinweis"), "{table}");
    }
    // The device is only one of two ways to an area.
    let hass = FakeHass::start().await;
    let running = start(&hass);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    states(&mut peer).await;
    registries(&mut peer, [Some(areas()), None, Some(entities())]).await;
    let table = running.await.unwrap().unwrap();
    assert!(table.contains("Bad        bad"), "{table}");
}

#[tokio::test(start_paused = true)]
async fn what_is_missing_is_explained() {
    let _german = speak(Language::De);
    let hass = FakeHass::start().await;
    let configured = home(&hass.url(), &[], &[], &[]);
    let mut unfinished = configured.clone();
    unfinished.url = None;
    for (keys, home) in [
        (Keys::with_token(&hass.url(), TOKEN), None),
        (Keys::with_token(&hass.url(), TOKEN), Some(&unfinished)),
        (Keys::default(), Some(&configured)),
    ] {
        let error = list::run(&keys, home).await.unwrap_err().to_string();
        assert!(error.contains("ledgedeck setup home-assistant"), "{error}");
    }

    let running = start(&hass);
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    let error = running.await.unwrap().unwrap_err().to_string();
    assert!(error.contains("Token abgelehnt"), "{error}");
}

fn fetch(hass: &FakeHass, chosen: &[&str]) -> JoinHandle<Result<List, list::Error>> {
    let mut home = home(&hass.url(), &[], &[], &[]);
    home.entities = chosen.iter().map(|id| id.to_string()).collect();
    let keys = Keys::with_token(&hass.url(), TOKEN);
    tokio::spawn(async move { list::fetch(&keys, &home).await })
}

/// Each as "id, name, area".
fn lines(devices: &[Listed]) -> Vec<String> {
    let area = |device: &Listed| device.area.clone().unwrap_or("–".into());
    devices
        .iter()
        .map(|device| format!("{}, {}, {}", device.id, device.name, area(device)))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn devices_have_a_kind_and_hidden_ones_are_apart() {
    let hass = FakeHass::start().await;
    let running = fetch(&hass, &["light.bad", "light.hidden"]);
    let mut peer = hass.accept().await;
    peer.authenticate().await;
    states(&mut peer).await;
    // An area without a name is none.
    let (mut areas, mut entities) = (areas(), entities());
    let area = json!({ "area_id": "nameless", "name": " " });
    areas.as_array_mut().unwrap().push(area);
    entities["entities"][5]["ai"] = "nameless".into();
    registries(&mut peer, [Some(areas), Some(devices()), Some(entities)]).await;
    // Nothing is asked about devices that have a state.
    assert!(peer.is_closed().await);
    let list = running.await.unwrap().unwrap();
    assert!(list.is_complete);
    let expected = [
        "light.bad, Bad, bad",
        "light.decke, Decke, Wohnzimmer",
        "light.stehlampe, Stehlampe, Wohnzimmer",
        "light.yaml, Aus YAML, –",
        "climate.bad, Heizung[2J, bad",
        "sensor.nameless, sensor.nameless, –",
        "sensor.text, Text ohne Einheit, –",
    ];
    assert_eq!(lines(&list.available), expected);
    let kinds: Vec<Kind> = list.available.iter().map(|device| device.kind).collect();
    assert_eq!(kinds[3..6], [Kind::Light, Kind::Climate, Kind::Sensor]);
    assert_eq!(lines(&list.hidden), ["light.hidden, Versteckt, Wohnzimmer"]);
    assert_eq!(list.inactive, []);
}

#[tokio::test(start_paused = true)]
async fn chosen_devices_without_a_state_are_looked_up() {
    let chosen = [
        "sensor.off",
        "light.bad",
        "light.gone",
        "sensor.renamed",
        "light.__impossible",
    ];
    let entry = |name: Value, area: Value, device: Value| json!({ "name": name, "original_name": "Alt", "area_id": area, "device_id": device });
    let answers = [
        Some(json!({
            "sensor.off": entry(Value::Null, Value::Null, json!("d2")),
            "sensor.renamed": entry(json!("Neu"), json!("bad"), json!("d1")),
            "light.gone": null,
        })),
        None,
    ];
    let expected: [&[&str]; 2] = [
        &["sensor.off, Alt, Wohnzimmer", "sensor.renamed, Neu, bad"],
        &[],
    ];
    for (answer, expected) in answers.into_iter().zip(expected) {
        let hass = FakeHass::start().await;
        let running = fetch(&hass, &chosen);
        let mut peer = hass.accept().await;
        peer.authenticate().await;
        states(&mut peer).await;
        registries(
            &mut peer,
            [Some(areas()), Some(devices()), Some(entities())],
        )
        .await;
        let request = peer.expect("config/entity_registry/get_entries").await;
        // An impossible ID would make Home Assistant refuse all of them.
        let asked = json!(["sensor.off", "light.gone", "sensor.renamed"]);
        assert_eq!(request["entity_ids"], asked);
        match answer {
            Some(answer) => peer.result(&request["id"], answer).await,
            None => peer.refuse(&request["id"], "unknown_command", "").await,
        }
        let list = running.await.unwrap().unwrap();
        assert_eq!(lines(&list.inactive), expected);
        assert_eq!(list.available.len(), 7);
    }
}

/// Everything but a note at one device is there already.
#[tokio::test(start_paused = true)]
async fn the_list_does_not_depend_on_the_last_request() {
    for is_closed in [true, false] {
        let hass = FakeHass::start().await;
        let running = fetch(&hass, &["sensor.off"]);
        let mut peer = hass.accept().await;
        peer.authenticate().await;
        states(&mut peer).await;
        registries(
            &mut peer,
            [Some(areas()), Some(devices()), Some(entities())],
        )
        .await;
        peer.expect("config/entity_registry/get_entries").await;
        let begin = Instant::now();
        let _silent = (!is_closed).then_some(peer);
        let list = running.await.unwrap().unwrap();
        assert_eq!(list.available.len(), 7);
        assert_eq!(list.inactive, []);
        // Whoever waits for the list does not wait much longer for that.
        assert!(begin.elapsed() <= Duration::from_secs(3));
    }
}

#[tokio::test(start_paused = true)]
async fn what_goes_wrong_can_be_told_apart() {
    let hass = FakeHass::start().await;
    let mut home = home(&hass.url(), &[], &[], &[]);
    let error = list::fetch(&Keys::default(), &home).await.unwrap_err();
    assert!(matches!(error, list::Error::NotSetUp), "{error:?}");
    let keys = Keys::with_token(&hass.url(), TOKEN);
    keys.lock(true);
    let error = list::fetch(&keys, &home).await.unwrap_err();
    assert!(matches!(error, list::Error::Keyring(_)), "{error:?}");

    let running = fetch(&hass, &[]);
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    let error = running.await.unwrap().unwrap_err();
    let rejected = connection::Error::TokenRejected;
    assert!(matches!(&error, list::Error::Connection(error) if *error == rejected));

    home.url = None;
    let error = list::fetch(&keys, &home).await.unwrap_err();
    assert!(matches!(error, list::Error::NotSetUp), "{error:?}");
}
