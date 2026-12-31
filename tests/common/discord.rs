//! Stand-ins for everything the Discord integration talks to. Each step is
//! taken by the test, so a fake that is not told to answer stays silent.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::bail;
use async_channel::{Receiver, Sender};
use ledgedeck::discord::auth::TokenEndpoint;
use ledgedeck::discord::client::{self, Services};
use ledgedeck::discord::{DiscordCmd, DiscordState, Input, Voice, guard};
use ledgedeck::secrets::{Secret, Store};
use ledgedeck::state::Event;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout, timeout_at};

pub const CLIENT_ID: &str = "123456789012345678";
/// With paused time this passes at once if nothing happens.
const PATIENCE: Duration = Duration::from_secs(1000);

const VOICE_FILE: &str = "state/voice.json";

pub const HANDSHAKE: u32 = 0;
pub const FRAME: u32 = 1;
pub const CLOSE: u32 = 2;
pub const PING: u32 = 3;
pub const PONG: u32 = 4;

/// Written independently of the code under test.
pub fn frame(op: u32, body: &str) -> Vec<u8> {
    let length = u32::try_from(body.len()).unwrap();
    [&op.to_le_bytes(), &length.to_le_bytes(), body.as_bytes()].concat()
}

pub fn update(data: &Value) -> Vec<u8> {
    let event = json!({
        "cmd": "DISPATCH", "evt": "VOICE_SETTINGS_UPDATE", "data": data, "nonce": null,
    });
    frame(FRAME, &event.to_string())
}

pub fn voice(mute: bool, deaf: bool) -> Value {
    json!({ "mute": mute, "deaf": deaf, "input": { "volume": 100 } })
}

/// What the deck asks for right after it has found this silent state.
pub fn affirmation(mute: bool, deaf: bool) -> Value {
    let mut args = json!({});
    if mute {
        args["mute"] = true.into();
    }
    if deaf {
        args["deaf"] = true.into();
    }
    args
}

/// Listens like a running Discord, in a directory of its own.
pub struct FakeDiscord {
    listener: UnixListener,
}

impl FakeDiscord {
    pub fn start(directory: &Path, index: u8) -> Self {
        let path = directory.join(format!("discord-ipc-{index}"));
        Self {
            listener: UnixListener::bind(path).unwrap(),
        }
    }

    pub async fn accept(&self) -> Peer {
        let accepted = timeout(PATIENCE, self.listener.accept()).await;
        let (stream, _) = accepted.expect("no connection").unwrap();
        Peer { stream }
    }

    /// Whether anybody connects within this time.
    pub async fn is_called_within(&self, time: Duration) -> bool {
        timeout(time, self.listener.accept()).await.is_ok()
    }
}

/// Discord's end of one connection.
pub struct Peer {
    stream: UnixStream,
}

#[derive(Debug)]
pub struct Request {
    pub cmd: String,
    pub evt: Value,
    pub args: Value,
    pub nonce: Value,
}

impl Request {
    fn read((op, mut body): (u32, Value), cmd: &str) -> Self {
        assert_eq!(op, FRAME);
        assert_eq!(body["cmd"], cmd, "{body}");
        Self {
            cmd: cmd.to_owned(),
            evt: body["evt"].take(),
            args: body["args"].take(),
            nonce: body["nonce"].take(),
        }
    }
}

impl Peer {
    async fn read(&mut self) -> Option<(u32, Value)> {
        let mut header = [0; 8];
        self.stream.read_exact(&mut header).await.ok()?;
        let [op, length] = [0, 4].map(|at| {
            let number = header[at..at + 4].try_into().unwrap();
            u32::from_le_bytes(number)
        });
        let mut body = vec![0; length as usize];
        self.stream.read_exact(&mut body).await.ok()?;
        Some((op, serde_json::from_slice(&body).unwrap()))
    }

    pub async fn frame(&mut self) -> (u32, Value) {
        let frame = timeout(PATIENCE, self.read()).await;
        frame.expect("no message").expect("connection closed")
    }

    /// The next request, which has to be this command.
    pub async fn expect(&mut self, cmd: &str) -> Request {
        Request::read(self.frame().await, cmd)
    }

    /// Answers heartbeats with this state for that long and counts them.
    /// Nothing else may arrive. The time should not end just as one is due.
    pub async fn idle(&mut self, time: Duration, data: &Value) -> usize {
        let end = Instant::now() + time;
        let mut heartbeats = 0;
        while let Ok(frame) = timeout_at(end, self.read()).await {
            let frame = frame.expect("connection closed");
            let request = Request::read(frame, "GET_VOICE_SETTINGS");
            self.answer(&request, data.clone()).await;
            heartbeats += 1;
        }
        heartbeats
    }

    /// Nothing arrives for this long.
    pub async fn is_left_alone_for(&mut self, time: Duration) -> bool {
        timeout(time, self.read()).await.is_err()
    }

    /// The other side has hung up without another word.
    pub async fn is_closed(&mut self) -> bool {
        let read = timeout(PATIENCE, self.read()).await;
        read.expect("still open").is_none()
    }

    /// Any bytes, for splitting and merging frames.
    pub async fn raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.unwrap();
    }

    pub async fn send(&mut self, body: &Value) {
        self.raw(&frame(FRAME, &body.to_string())).await;
    }

    pub async fn answer(&mut self, request: &Request, data: Value) {
        self.send(&json!({
            "cmd": request.cmd, "evt": null, "data": data, "nonce": request.nonce,
        }))
        .await;
    }

    pub async fn reject(&mut self, request: &Request, code: i64, message: &str) {
        let data = json!({ "code": code, "message": message });
        self.send(&json!({
            "cmd": request.cmd, "evt": "ERROR", "data": data, "nonce": request.nonce,
        }))
        .await;
    }

    pub async fn push(&mut self, data: &Value) {
        self.raw(&update(data)).await;
    }

    pub async fn close(&mut self, code: i64) {
        let body = json!({ "code": code, "message": "bye" });
        self.raw(&frame(CLOSE, &body.to_string())).await;
    }

    /// Answers the handshake and returns the application ID.
    pub async fn ready(&mut self) -> String {
        let (op, hello) = self.frame().await;
        assert_eq!((op, &hello["v"]), (HANDSHAKE, &json!(1)));
        self.send(&json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }))
            .await;
        hello["client_id"].as_str().unwrap().to_owned()
    }

    /// Accepts the login and returns the access token.
    pub async fn authenticate(&mut self) -> String {
        let request = self.expect("AUTHENTICATE").await;
        self.answer(&request, json!({ "scopes": [] })).await;
        request.args["access_token"].as_str().unwrap().to_owned()
    }

    pub async fn subscribe(&mut self) {
        let request = self.expect("SUBSCRIBE").await;
        assert_eq!(request.evt, "VOICE_SETTINGS_UPDATE");
        let data = json!({ "evt": "VOICE_SETTINGS_UPDATE" });
        self.answer(&request, data).await;
    }

    /// Everything up to the question for the first state, answered with this.
    pub async fn greet(&mut self, mute: bool, deaf: bool) {
        self.ready().await;
        self.authenticate().await;
        self.subscribe().await;
        let request = self.expect("GET_VOICE_SETTINGS").await;
        self.answer(&request, voice(mute, deaf)).await;
    }

    /// Everything up to a working connection in this state. If it is silent,
    /// the deck affirms exactly that.
    pub async fn welcome(&mut self, mute: bool, deaf: bool) {
        self.greet(mute, deaf).await;
        if mute || deaf {
            let request = self.expect_set(&affirmation(mute, deaf)).await;
            self.answer(&request, voice(mute, deaf)).await;
        }
    }

    /// The next request, which has to be this change.
    pub async fn expect_set(&mut self, args: &Value) -> Request {
        let request = self.expect("SET_VOICE_SETTINGS").await;
        assert_eq!(&request.args, args);
        request
    }
}

/// Discord's token endpoint.
pub struct FakeEndpoint {
    listener: TcpListener,
}

pub struct TokenRequest {
    pub form: HashMap<String, String>,
    pub head: String,
    stream: TcpStream,
}

impl FakeEndpoint {
    pub async fn start() -> Self {
        Self {
            listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
        }
    }

    pub fn endpoint(&self) -> TokenEndpoint {
        let address = self.listener.local_addr().unwrap();
        TokenEndpoint::at(format!("http://{address}/token"))
    }

    pub async fn request(&self) -> TokenRequest {
        let accepted = timeout(PATIENCE, self.listener.accept()).await;
        let (mut stream, _) = accepted.expect("no token request").unwrap();
        let mut bytes = Vec::new();
        loop {
            let text = String::from_utf8(bytes.clone()).unwrap();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let length = head
                    .to_lowercase()
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok());
                if Some(body.len()) == length {
                    let url = reqwest::Url::parse(&format!("http://form/?{body}")).unwrap();
                    return TokenRequest {
                        form: url.query_pairs().into_owned().collect(),
                        head: head.to_owned(),
                        stream,
                    };
                }
            }
            assert_ne!(stream.read_buf(&mut bytes).await.unwrap(), 0);
        }
    }

    pub async fn is_called_within(&self, time: Duration) -> bool {
        timeout(time, self.listener.accept()).await.is_ok()
    }
}

impl TokenRequest {
    pub async fn answer(mut self, status: u16, headers: &str, body: &str) {
        let length = body.len();
        let answer = format!(
            "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {length}\r\n{headers}\r\n{body}"
        );
        self.stream.write_all(answer.as_bytes()).await.unwrap();
    }

    /// New tokens called `access-<name>` and `refresh-<name>`, for a week.
    pub async fn grant(self, name: &str) {
        let body = json!({
            "access_token": format!("access-{name}"),
            "refresh_token": format!("refresh-{name}"),
            "expires_in": 604_800,
            "token_type": "Bearer",
        });
        self.answer(200, "", &body.to_string()).await;
    }
}

/// A keyring in memory. Clones share their content.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore(Arc<Mutex<Stored>>);

#[derive(Debug, Default)]
struct Stored {
    secrets: HashMap<String, Secret>,
    locked: bool,
}

impl MemoryStore {
    /// Tokens as they are stored, expiring after `hours`.
    pub fn with_tokens(name: &str, hours: u64) -> Self {
        let store = Self::default();
        store.put_tokens(name, hours);
        store
    }

    /// Without saying to which application they belong.
    pub fn put_tokens(&self, name: &str, hours: u64) {
        self.put(name, hours, None);
    }

    pub fn put_tokens_of(&self, client_id: &str, name: &str, hours: u64) {
        self.put(name, hours, Some(client_id));
    }

    fn put(&self, name: &str, hours: u64, client_id: Option<&str>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let mut tokens = json!({
            "access_token": format!("access-{name}"),
            "refresh_token": format!("refresh-{name}"),
            "expires_at": now.as_secs() + hours * 3600,
        });
        if let Some(client_id) = client_id {
            tokens["client_id"] = client_id.into();
        }
        let secret = Secret::new(tokens.to_string());
        let mut stored = self.0.lock().unwrap();
        stored.secrets.insert("discord".into(), secret);
    }

    pub fn tokens(&self) -> Option<Value> {
        let stored = self.0.lock().unwrap();
        let secret = stored.secrets.get("discord")?;
        Some(serde_json::from_str(secret.expose()).unwrap())
    }

    pub fn lock(&self, locked: bool) {
        self.0.lock().unwrap().locked = locked;
    }
}

impl Store for MemoryStore {
    async fn get(&self, kind: &str) -> anyhow::Result<Option<Secret>> {
        let stored = self.0.lock().unwrap();
        if stored.locked {
            bail!("gesperrt");
        }
        Ok(stored.secrets.get(kind).cloned())
    }

    async fn set(&self, kind: &str, value: Secret) -> anyhow::Result<()> {
        let mut stored = self.0.lock().unwrap();
        if stored.locked {
            bail!("gesperrt");
        }
        stored.secrets.insert(kind.to_owned(), value);
        Ok(())
    }

    async fn delete(&self, kind: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().secrets.remove(kind);
        Ok(())
    }
}

/// The integration under test with fakes on all sides.
pub struct Deck {
    pub runtime_dir: TempDir,
    pub voice_file: PathBuf,
    running: JoinHandle<()>,
    pub store: MemoryStore,
    pub tokens: FakeEndpoint,
    inputs: Sender<Input>,
    events: Receiver<Event>,
    /// The last known voice state among the events that have been read.
    seen: Cell<Voice>,
}

impl Deck {
    /// Runs without a configuration.
    pub async fn start(store: MemoryStore) -> Self {
        Self::start_in(tempfile::tempdir().unwrap(), store).await
    }

    /// Runs without a configuration, after an earlier deck has seen this state.
    pub async fn with_saved(mute: bool, deaf: bool) -> Self {
        let runtime_dir = tempfile::tempdir().unwrap();
        let voice_file = runtime_dir.path().join(VOICE_FILE);
        guard::save(&voice_file, Voice { mute, deaf }).unwrap();
        Self::start_in(runtime_dir, MemoryStore::with_tokens("old", 100)).await
    }

    async fn start_in(runtime_dir: TempDir, store: MemoryStore) -> Self {
        let voice_file = runtime_dir.path().join(VOICE_FILE);
        let tokens = FakeEndpoint::start().await;
        let services = Services {
            runtime_dir: runtime_dir.path().to_owned(),
            store: store.clone(),
            endpoint: tokens.endpoint(),
        };
        let (inputs, receiver) = async_channel::unbounded();
        let (sender, events) = async_channel::unbounded();
        let run = client::run(services, voice_file.clone(), receiver, sender);
        Self {
            running: tokio::spawn(run),
            runtime_dir,
            voice_file,
            store,
            tokens,
            inputs,
            events,
            seen: Cell::new(Voice {
                mute: false,
                deaf: false,
            }),
        }
    }

    /// As after `kill -9`: ends in the middle of whatever it is doing, and a
    /// new deck starts with what the old one has left behind.
    pub async fn killed_and_restarted(self) -> Self {
        self.running.abort();
        let _ = self.running.await;
        let deck = Self::start_in(self.runtime_dir, self.store).await;
        deck.configure(Some(CLIENT_ID));
        deck
    }

    /// Ends the integration without a word, as a panic would.
    pub fn abort(&self) {
        self.running.abort();
    }

    /// Waits until the file on the disk contains this state.
    pub async fn has_saved(&self, mute: bool, deaf: bool) {
        for _ in 0..200 {
            if self.saved() == Some(Voice { mute, deaf }) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        panic!("saved: {:?}", self.saved());
    }

    pub fn saved(&self) -> Option<Voice> {
        guard::load(&self.voice_file)
    }

    /// Logged in and configured, with Discord running.
    pub async fn with_discord() -> (Self, FakeDiscord) {
        let deck = Self::start(MemoryStore::with_tokens("old", 100)).await;
        let discord = deck.discord();
        deck.configure(Some(CLIENT_ID));
        (deck, discord)
    }

    /// Connected in this state; its events up to that point are consumed.
    pub async fn online(mute: bool, deaf: bool) -> (Self, FakeDiscord, Peer) {
        let (deck, discord) = Self::with_discord().await;
        let mut peer = discord.accept().await;
        peer.welcome(mute, deaf).await;
        while deck.state().await.voice.is_none() {}
        (deck, discord, peer)
    }

    pub fn discord(&self) -> FakeDiscord {
        FakeDiscord::start(self.runtime_dir.path(), 0)
    }

    pub fn configure(&self, client_id: Option<&str>) {
        self.input(Input::Configured(client_id.map(str::to_owned)));
    }

    pub fn command(&self, command: DiscordCmd) {
        self.input(Input::Command(command, Instant::now()));
    }

    /// Like a user who reacts to the latest event the test has read.
    pub fn tap_mic(&self) {
        self.command(DiscordCmd::ToggleMic {
            seen: self.seen.get(),
        });
    }

    pub fn tap_sound(&self) {
        self.command(DiscordCmd::ToggleDeaf {
            seen: self.seen.get(),
        });
    }

    pub fn input(&self, input: Input) {
        self.inputs.try_send(input).unwrap();
    }

    pub async fn event(&self) -> Event {
        let event = timeout(PATIENCE, self.events.recv()).await;
        event.expect("no change").unwrap()
    }

    /// The next change of state.
    pub async fn state(&self) -> DiscordState {
        match self.event().await {
            Event::Discord(state) => {
                self.seen.set(state.voice.unwrap_or(self.seen.get()));
                state
            }
            other => panic!("{other:?}"),
        }
    }

    /// Reads an event if there is one already.
    pub async fn is_changed(&self) -> bool {
        timeout(Duration::ZERO, self.state()).await.is_ok()
    }

    pub async fn is_unchanged_for(&self, time: Duration) -> bool {
        timeout(time, self.events.recv()).await.is_err()
    }
}
