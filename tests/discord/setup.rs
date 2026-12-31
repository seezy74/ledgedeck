use std::fs;
use std::io::{BufReader, Cursor};
use std::path::PathBuf;
use std::time::Duration;

use ledgedeck::config::{default_text, parse};
use ledgedeck::dialogue;
use ledgedeck::discord::client::Services;
use ledgedeck::discord::setup;
use ledgedeck::fl;
use ledgedeck::i18n::{Language, speak};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::common::discord::{CLIENT_ID, FakeDiscord, FakeEndpoint, MemoryStore, Peer, voice};

const DEFAULT: &str = default_text(Language::De);

/// `ledgedeck setup discord` with typed lines as input.
struct Terminal {
    directory: TempDir,
    store: MemoryStore,
    tokens: FakeEndpoint,
}

type Outcome = (anyhow::Result<String>, String);

impl Terminal {
    async fn new() -> Self {
        let terminal = Self {
            directory: tempfile::tempdir().unwrap(),
            store: MemoryStore::default(),
            tokens: FakeEndpoint::start().await,
        };
        fs::write(terminal.config(), DEFAULT).unwrap();
        terminal
    }

    fn config(&self) -> PathBuf {
        self.directory.path().join("config.toml")
    }

    fn discord(&self) -> FakeDiscord {
        FakeDiscord::start(self.directory.path(), 0)
    }

    fn type_in(&self, lines: &str) -> JoinHandle<Outcome> {
        let services = Services {
            runtime_dir: self.directory.path().to_owned(),
            store: self.store.clone(),
            endpoint: self.tokens.endpoint(),
        };
        let config = self.config();
        let mut input = BufReader::new(Cursor::new(lines.to_owned()));
        tokio::spawn(async move {
            let mut output = Vec::new();
            let hidden = || unreachable!("nothing is secret here");
            let mut terminal = dialogue::Terminal::new(&mut input, &mut output, hidden);
            let result = setup::run(&services, &config, &mut terminal).await;
            (result, String::from_utf8(output).unwrap())
        })
    }

    fn assert_untouched(&self) {
        assert_eq!(fs::read_to_string(self.config()).unwrap(), DEFAULT);
        assert_eq!(self.store.tokens(), None);
    }
}

/// Accepts the handshake and returns what the consent is asked for.
async fn asked(discord: &FakeDiscord) -> (Peer, crate::common::discord::Request) {
    let mut peer = discord.accept().await;
    assert_eq!(peer.ready().await, CLIENT_ID);
    let request = peer.expect("AUTHORIZE").await;
    (peer, request)
}

fn error(outcome: Outcome) -> String {
    format!("{:#}", outcome.0.unwrap_err())
}

#[tokio::test(start_paused = true)]
async fn the_whole_way_to_a_login() {
    let _german = speak(Language::De);
    let terminal = Terminal::new().await;
    let discord = terminal.discord();
    let running = terminal.type_in(&format!("\nLedgeDeck\n {CLIENT_ID} \n"));

    let (mut peer, request) = asked(&discord).await;
    let args = &request.args;
    assert_eq!(args["client_id"], CLIENT_ID);
    assert_eq!(
        args["scopes"],
        json!(["rpc", "rpc.voice.read", "rpc.voice.write"])
    );
    assert_eq!(args["code_challenge_method"], "S256");
    assert_eq!(args["redirect_uri"], Value::Null);
    // Takes longer than any other answer.
    tokio::time::sleep(Duration::from_secs(110)).await;
    peer.answer(&request, json!({ "code": "code-1" })).await;

    let exchange = terminal.tokens.request().await;
    assert_eq!(exchange.form["grant_type"], "authorization_code");
    assert_eq!(exchange.form["code"], "code-1");
    assert_eq!(exchange.form["client_id"], CLIENT_ID);
    assert_eq!(exchange.form["redirect_uri"], "http://127.0.0.1");
    assert_eq!(exchange.form.len(), 5);
    let verifier = exchange.form["code_verifier"].clone();
    assert!((43..=128).contains(&verifier.len()));
    exchange.grant("new").await;

    assert_eq!(peer.authenticate().await, "access-new");
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    assert_eq!(terminal.store.tokens(), None);
    peer.answer(&request, voice(true, false)).await;
    // Closed without having changed anything.
    assert!(peer.is_closed().await);

    let (result, output) = running.await.unwrap();
    assert_eq!(result.unwrap(), CLIENT_ID);
    assert_eq!(
        terminal.store.tokens().unwrap()["refresh_token"],
        "refresh-new"
    );
    assert_eq!(terminal.store.tokens().unwrap()["client_id"], CLIENT_ID);
    let config = fs::read_to_string(terminal.config()).unwrap();
    let id = parse(&config).unwrap().discord_client_id;
    assert_eq!(id.as_deref(), Some(CLIENT_ID));

    assert_eq!(output.matches("nur aus Ziffern").count(), 2, "{output}");
    assert!(output.contains("Mikro stumm, Ton an"), "{output}");
    for secret in ["code-1", "access-", "refresh-", &verifier] {
        assert!(!output.contains(secret), "{output}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_terminal_shows_exactly_this() {
    let english = include_str!("../fixtures/setup-discord.en.txt");
    assert_eq!(screen(Language::En).await, english);
    let german = include_str!("../fixtures/setup-discord.txt");
    assert_eq!(screen(Language::De).await, german);
}

/// Everything that is on the screen, and the errors that say what to do.
async fn screen(language: Language) -> String {
    let _language = speak(language);
    let terminal = Terminal::new().await;
    let mut shown = String::new();
    let mut note = |(result, output): Outcome| {
        let end = match result {
            Ok(id) => format!("-> {id}"),
            Err(error) => fl!("error", reason = format!("{error:#}")),
        };
        shown += &format!("{output}{end}\n=====\n");
    };
    note(terminal.type_in("abc\n").await.unwrap());
    note(terminal.type_in(CLIENT_ID).await.unwrap());
    let discord = terminal.discord();
    for (code, message) in [
        (5000, "Missing \"redirect_uri\" in request."),
        (5000, "access_denied"),
    ] {
        let running = terminal.type_in(CLIENT_ID);
        let (mut peer, request) = asked(&discord).await;
        peer.reject(&request, code, message).await;
        note(running.await.unwrap());
    }
    let running = terminal.type_in(CLIENT_ID);
    let _silent = discord.accept().await;
    note(running.await.unwrap());

    let running = terminal.type_in(CLIENT_ID);
    let (mut peer, request) = asked(&discord).await;
    peer.answer(&request, json!({ "code": "code-1" })).await;
    terminal.tokens.request().await.grant("new").await;
    peer.authenticate().await;
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    peer.answer(&request, voice(true, false)).await;
    note(running.await.unwrap());
    // Now there is a default.
    note(terminal.type_in("").await.unwrap());
    shown
}

#[tokio::test(start_paused = true)]
async fn the_configured_id_is_the_default() {
    let _german = speak(Language::De);
    let terminal = Terminal::new().await;
    let discord = terminal.discord();
    let config = format!("{DEFAULT}\n[discord]\nclient_id = \"{CLIENT_ID}\"\n");
    fs::write(terminal.config(), config).unwrap();
    let running = terminal.type_in("\n");
    asked(&discord).await;
    let (_, output) = running.await.unwrap();
    assert!(output.contains(&format!("Eingabetaste für {CLIENT_ID}")));
}

#[tokio::test(start_paused = true)]
async fn a_missing_redirect_is_explained() {
    let _german = speak(Language::De);
    let terminal = Terminal::new().await;
    let discord = terminal.discord();
    let running = terminal.type_in(CLIENT_ID);
    let (mut peer, request) = asked(&discord).await;
    peer.reject(&request, 5000, "Missing \"redirect_uri\" in request.")
        .await;
    let error = error(running.await.unwrap());
    assert!(error.contains("Weiterleitung"), "{error}");
    assert!(error.contains("http://127.0.0.1"), "{error}");
    assert!(error.contains("Save Changes"), "{error}");
    terminal.assert_untouched();
}

#[tokio::test(start_paused = true)]
async fn a_blocked_discord_is_explained() {
    let _german = speak(Language::De);
    let terminal = Terminal::new().await;
    let discord = terminal.discord();
    let running = terminal.type_in(CLIENT_ID);
    let _silent = discord.accept().await;
    let begin = Instant::now();
    let (result, output) = running.await.unwrap();
    assert_eq!(begin.elapsed().as_secs(), 35);
    // Said before the wait, not after it.
    assert!(output.contains("halbe Minute"), "{output}");
    let error_text = format!("{:#}", result.unwrap_err());
    assert!(error_text.contains("bremst"), "{error_text}");
    assert!(error_text.contains("Freigabefenster"), "{error_text}");

    // The same if nobody answers the window.
    let running = terminal.type_in(CLIENT_ID);
    let (_peer, _request) = asked(&discord).await;
    let begin = Instant::now();
    let error_text = error(running.await.unwrap());
    assert_eq!(begin.elapsed().as_secs(), 120);
    assert!(error_text.contains("Freigabefenster"), "{error_text}");
    terminal.assert_untouched();
}

/// Until the new login has proved itself, the deck goes on with the old one.
#[tokio::test(start_paused = true)]
async fn the_old_login_stays_until_the_new_one_works() {
    for refuse_token in [true, false] {
        let terminal = Terminal::new().await;
        terminal.store.put_tokens("old", 100);
        let discord = terminal.discord();
        let running = terminal.type_in(CLIENT_ID);
        let (mut peer, request) = asked(&discord).await;
        peer.answer(&request, json!({ "code": "code-1" })).await;
        terminal.tokens.request().await.grant("new").await;
        if refuse_token {
            let request = peer.expect("AUTHENTICATE").await;
            peer.reject(&request, 4009, "Invalid token").await;
        } else {
            peer.authenticate().await;
            let request = peer.expect("GET_VOICE_SETTINGS").await;
            peer.reject(&request, 4006, "no").await;
        }
        error(running.await.unwrap());
        let stored = terminal.store.tokens().unwrap();
        assert_eq!(stored["access_token"], "access-old");
        assert_eq!(fs::read_to_string(terminal.config()).unwrap(), DEFAULT);
    }
}

#[tokio::test(start_paused = true)]
async fn other_failures_change_nothing_either() {
    let _german = speak(Language::De);
    let terminal = Terminal::new().await;
    let not_running = error(terminal.type_in(CLIENT_ID).await.unwrap());
    assert!(not_running.contains("Discord läuft nicht"), "{not_running}");

    let discord = terminal.discord();
    let running = terminal.type_in(CLIENT_ID);
    let mut peer = discord.accept().await;
    peer.close(4000).await;
    let unknown = error(running.await.unwrap());
    assert!(unknown.contains("kennt diese Application ID nicht"));

    let running = terminal.type_in(CLIENT_ID);
    let (mut peer, request) = asked(&discord).await;
    peer.reject(&request, 5000, "access_denied").await;
    let cancelled = error(running.await.unwrap());
    assert!(cancelled.contains("Abbrechen"), "{cancelled}");

    let running = terminal.type_in(CLIENT_ID);
    let (mut peer, request) = asked(&discord).await;
    peer.answer(&request, json!({ "code": "code-1" })).await;
    let exchange = terminal.tokens.request().await;
    exchange
        .answer(401, "", "{\"error\":\"invalid_client\"}")
        .await;
    let public = error(running.await.unwrap());
    assert!(public.contains("Public Client"), "{public}");

    let aborted = error(terminal.type_in("abc\n").await.unwrap());
    assert!(aborted.contains("Abgebrochen"), "{aborted}");

    terminal.store.lock(true);
    let locked = error(terminal.type_in(CLIENT_ID).await.unwrap());
    assert!(locked.contains("gesperrt"), "{locked}");
    terminal.store.lock(false);
    terminal.assert_untouched();

    fs::write(terminal.config(), "[[page]\n").unwrap();
    let invalid = error(terminal.type_in(CLIENT_ID).await.unwrap());
    assert!(invalid.contains("Zeile 1"), "{invalid}");
}
