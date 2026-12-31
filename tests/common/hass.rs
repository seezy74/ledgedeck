//! Stand-ins for Home Assistant and the keyring. Each step is taken by the
//! test, so a server that is not told to answer stays silent.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::bail;
use async_channel::{Receiver, Sender};
use futures_util::{SinkExt, StreamExt};
use ledgedeck::config::Home;
use ledgedeck::hass::{HassCmd, Input, client};
use ledgedeck::secrets::{Secret, Store};
use ledgedeck::state::{Event, Link};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::protocol::frame::Frame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::{Data, OpCode};
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{WebSocketStream, accept_async, accept_hdr_async};

pub const TOKEN: &str = "token-old";
/// With paused time this passes at once if nothing happens.
const PATIENCE: Duration = Duration::from_secs(1000);

pub struct FakeHass {
    listener: TcpListener,
}

impl FakeHass {
    pub async fn start() -> Self {
        Self {
            listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
        }
    }

    /// As it stands in the configuration.
    pub fn url(&self) -> String {
        format!("http://{}", self.listener.local_addr().unwrap())
    }

    /// A connection that does not speak WebSocket yet.
    pub async fn accept_raw(&self) -> TcpStream {
        let accepted = timeout(PATIENCE, self.listener.accept()).await;
        let (stream, _) = accepted.expect("no connection").unwrap();
        // The paused clock does not wait for what the kernel holds back.
        stream.set_nodelay(true).unwrap();
        stream
    }

    /// Answers like a web server that has no WebSocket.
    pub async fn accept_http(&self, status: u16) {
        let mut stream = self.accept_raw().await;
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            assert_ne!(stream.read_buf(&mut request).await.unwrap(), 0);
        }
        let answer = format!("HTTP/1.1 {status} X\r\ncontent-length: 0\r\n\r\n");
        stream.write_all(answer.as_bytes()).await.unwrap();
    }

    pub async fn accept(&self) -> Peer {
        let stream = self.accept_raw().await;
        let mut path = String::new();
        let note_path = |request: &Request, response: Response| -> Result<_, ErrorResponse> {
            path = request.uri().to_string();
            Ok(response)
        };
        let socket = accept_hdr_async(stream, note_path).await.unwrap();
        Peer { socket, path }
    }

    pub async fn is_called_within(&self, time: Duration) -> bool {
        timeout(time, self.listener.accept()).await.is_ok()
    }

    /// Asks whoever calls for the login, as anybody could, and returns all that it
    /// is told. `None` if nobody has called.
    pub async fn overhear(&self, time: Duration) -> Option<String> {
        let (stream, _) = timeout(time, self.listener.accept()).await.ok()?.unwrap();
        stream.set_nodelay(true).unwrap();
        let socket = accept_async(stream).await.unwrap();
        let path = String::new();
        let mut peer = Peer { socket, path };
        peer.send(json!({ "type": "auth_required", "ha_version": "2026.1.0" }))
            .await;
        Some(peer.next().await.to_string())
    }
}

/// Home Assistant's end of one connection.
pub struct Peer {
    socket: WebSocketStream<TcpStream>,
    pub path: String,
}

impl Peer {
    async fn read(&mut self) -> Option<Value> {
        let message = self.socket.next().await?.ok()?;
        match message {
            Message::Text(text) => Some(serde_json::from_str(&text).unwrap()),
            Message::Close(_) => None,
            other => panic!("{other:?}"),
        }
    }

    pub async fn next(&mut self) -> Value {
        let message = timeout(PATIENCE, self.read()).await;
        message.expect("no message").expect("connection closed")
    }

    /// The next message, which has to be of this type.
    pub async fn expect(&mut self, kind: &str) -> Value {
        let message = self.next().await;
        assert_eq!(message["type"], kind, "{message}");
        message
    }

    /// The next service call as domain, service, data and entity.
    pub async fn call(&mut self) -> (Value, String, Value) {
        let mut call = self.expect("call_service").await;
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let name = format!(
            "{}.{} {}",
            text(&call["domain"]),
            text(&call["service"]),
            text(&call["target"]["entity_id"])
        );
        (call["id"].take(), name, call["service_data"].take())
    }

    /// Answers pings for that long and counts them. Nothing else may arrive.
    pub async fn idle(&mut self, time: Duration) -> usize {
        let end = Instant::now() + time;
        let mut pings = 0;
        while let Ok(message) = timeout_at(end, self.read()).await {
            let message = message.expect("connection closed");
            assert_eq!(message["type"], "ping", "{message}");
            self.send(json!({ "id": message["id"], "type": "pong" }))
                .await;
            pings += 1;
        }
        pings
    }

    /// The other side has hung up without another word.
    pub async fn is_closed(&mut self) -> bool {
        let read = timeout(PATIENCE, self.read()).await;
        read.expect("still open").is_none()
    }

    /// Whether the other side has given up the connection together with all that
    /// was still on the way, instead of only saying that nothing more comes.
    pub async fn is_reset(&mut self) -> bool {
        loop {
            let message = timeout(PATIENCE, self.socket.next()).await;
            match message.expect("still open") {
                Some(Ok(_)) => {}
                Some(Err(Error::Io(error))) => {
                    return error.kind() == io::ErrorKind::ConnectionReset;
                }
                _ => return false,
            }
        }
    }

    pub async fn send(&mut self, message: Value) {
        self.send_text(message.to_string()).await;
    }

    /// Any text. The other side may hang up before the end of it.
    pub async fn send_text(&mut self, text: String) {
        let _ = self.socket.send(Message::text(text)).await;
    }

    /// One message in two frames.
    pub async fn send_in_two(&mut self, first: &str, second: &str) {
        for (text, code, last) in [(first, Data::Text, false), (second, Data::Continue, true)] {
            let frame = Frame::message(text.to_owned(), OpCode::Data(code), last);
            let _ = self.socket.send(Message::Frame(frame)).await;
        }
    }

    pub async fn result(&mut self, id: &Value, result: Value) {
        self.send(json!({ "id": id, "type": "result", "success": true, "result": result }))
            .await;
    }

    pub async fn refuse(&mut self, id: &Value, code: &str, message: &str) {
        let error = json!({ "code": code, "message": message });
        self.send(json!({ "id": id, "type": "result", "success": false, "error": error }))
            .await;
    }

    pub async fn event(&mut self, subscription: &Value, event: Value) {
        self.send(json!({ "id": subscription, "type": "event", "event": event }))
            .await;
    }

    /// Asks for the login and returns the token.
    pub async fn token(&mut self) -> String {
        self.send(json!({ "type": "auth_required", "ha_version": "2026.1.0" }))
            .await;
        let auth = self.expect("auth").await;
        auth["access_token"].as_str().unwrap().to_owned()
    }

    pub async fn authenticate(&mut self) -> String {
        let token = self.token().await;
        self.accept_token().await;
        token
    }

    pub async fn accept_token(&mut self) {
        self.send(json!({ "type": "auth_ok", "ha_version": "2026.1.0" }))
            .await;
    }

    pub async fn reject_token(&mut self) {
        self.send(json!({ "type": "auth_invalid", "message": format!("Invalid {TOKEN}") }))
            .await;
        self.socket.close(None).await.unwrap();
    }

    /// Accepts the subscription and returns its number and its entities.
    pub async fn subscribe(&mut self, states: Value) -> (Value, Value) {
        let mut request = self.expect("subscribe_entities").await;
        let id = request["id"].take();
        self.result(&id, Value::Null).await;
        self.event(&id, json!({ "a": states })).await;
        (id, request["entity_ids"].take())
    }
}

/// Ways to write this address so that it looks like the user's own: the end is all that
/// a short field shows, and a terminal obeys what is not visible.
pub fn disguises(url: &str) -> [String; 3] {
    let own = "http://192.168.1.20:8123";
    let hidden = format!("\u{1b}[2K\rAdresse (Eingabetaste für {own}): \u{202e}");
    [
        format!("{url}/?{}{own}", " ".repeat(300)),
        format!("{url}/?{hidden}"),
        format!("{url}/#{hidden}"),
    ]
}

/// What the keyring has for a token that was entered for this address.
pub fn entry(url: &str, token: &str) -> String {
    let socket = url.replacen("http", "ws", 1) + "/api/websocket";
    json!({ "address": socket, "token": token }).to_string()
}

/// A keyring in memory. Clones share their content.
#[derive(Debug, Clone, Default)]
pub struct Keys(Arc<Mutex<Stored>>);

#[derive(Debug, Default)]
struct Stored {
    entry: Option<Secret>,
    locked: bool,
}

impl Keys {
    pub fn with_token(url: &str, token: &str) -> Self {
        Self::with_entry(&entry(url, token))
    }

    pub fn with_entry(entry: &str) -> Self {
        let keys = Self::default();
        keys.put(entry);
        keys
    }

    pub fn put(&self, entry: &str) {
        self.0.lock().unwrap().entry = Some(Secret::new(entry));
    }

    pub fn entry(&self) -> Option<String> {
        let stored = self.0.lock().unwrap();
        stored.entry.as_ref().map(|entry| entry.expose().to_owned())
    }

    pub fn lock(&self, locked: bool) {
        self.0.lock().unwrap().locked = locked;
    }
}

impl Store for Keys {
    async fn get(&self, kind: &str) -> anyhow::Result<Option<Secret>> {
        assert_eq!(kind, "home-assistant");
        let stored = self.0.lock().unwrap();
        if stored.locked {
            bail!("gesperrt");
        }
        Ok(stored.entry.clone())
    }

    async fn set(&self, kind: &str, value: Secret) -> anyhow::Result<()> {
        assert_eq!(kind, "home-assistant");
        let mut stored = self.0.lock().unwrap();
        if stored.locked {
            bail!("gesperrt");
        }
        stored.entry = Some(value);
        Ok(())
    }

    async fn delete(&self, kind: &str) -> anyhow::Result<()> {
        assert_eq!(kind, "home-assistant");
        self.0.lock().unwrap().entry = None;
        Ok(())
    }
}

/// The integration under test.
pub struct Deck {
    pub keys: Keys,
    inputs: Sender<Input>,
    events: Receiver<Event>,
}

impl Deck {
    /// Runs without a configuration.
    pub fn start(keys: Keys) -> Self {
        let (inputs, receiver) = async_channel::unbounded();
        let (sender, events) = async_channel::unbounded();
        tokio::spawn(client::run(keys.clone(), receiver, sender));
        Self {
            keys,
            inputs,
            events,
        }
    }

    /// Set up for these devices of this server.
    pub fn with(hass: &FakeHass, climate: &[&str], lights: &[&str], sensors: &[&str]) -> Self {
        let deck = Self::start(Keys::with_token(&hass.url(), TOKEN));
        deck.configure(Some(home(&hass.url(), climate, lights, sensors)));
        deck
    }

    /// Connected with `light.a`, which is on at 50 percent and can be dimmed.
    /// Returns the number of the subscription as well.
    pub async fn with_light() -> (Self, FakeHass, Peer, Value) {
        let hass = FakeHass::start().await;
        let deck = Self::with(&hass, &[], &["light.a"], &[]);
        let (peer, subscription) = deck.connect_light(&hass).await;
        (deck, hass, peer, subscription)
    }

    /// The same for the next connection.
    pub async fn connect_light(&self, hass: &FakeHass) -> (Peer, Value) {
        let mut peer = hass.accept().await;
        peer.authenticate().await;
        let attributes = json!({ "brightness": 128, "supported_color_modes": ["hs"] });
        let states = json!({ "light.a": { "s": "on", "a": attributes } });
        let (subscription, _) = peer.subscribe(states).await;
        while self.event().await != Event::HassLink(Link::Online) {}
        (peer, subscription)
    }

    pub fn configure(&self, home: Option<Home>) {
        self.input(Input::Configured(home));
    }

    pub fn command(&self, command: HassCmd) {
        self.input(Input::Command(command, Instant::now()));
    }

    pub fn input(&self, input: Input) {
        self.inputs.try_send(input).unwrap();
    }

    pub async fn event(&self) -> Event {
        let event = timeout(PATIENCE, self.events.recv()).await;
        event.expect("no change").unwrap()
    }

    /// The next event, which has to be about the connection.
    pub async fn link(&self) -> Link {
        match self.event().await {
            Event::HassLink(link) => link,
            other => panic!("{other:?}"),
        }
    }

    pub async fn is_unchanged_for(&self, time: Duration) -> bool {
        timeout(time, self.events.recv()).await.is_err()
    }
}

pub fn home(url: &str, climate: &[&str], lights: &[&str], sensors: &[&str]) -> Home {
    let entities = [climate, lights, sensors].concat();
    Home {
        url: Some(url.to_owned()),
        entities: entities.into_iter().map(str::to_owned).collect(),
        names: HashMap::new(),
    }
}
