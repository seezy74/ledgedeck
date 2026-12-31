use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufReader, Cursor};
use std::path::PathBuf;

use ledgedeck::config::{default_text, parse};
use ledgedeck::dialogue;
use ledgedeck::fl;
use ledgedeck::hass::setup;
use ledgedeck::i18n::{Language, speak};
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;
use tokio::task::JoinHandle;

use crate::fake::{FakeHass, Keys, disguises, entry};

const DEFAULT: &str = default_text(Language::De);

/// `ledgedeck setup home-assistant` with typed lines and hidden lines as input.
struct Terminal {
    directory: TempDir,
    keys: Keys,
}

type Outcome = (anyhow::Result<String>, String);

impl Terminal {
    fn new() -> Self {
        let terminal = Self {
            directory: tempfile::tempdir().unwrap(),
            keys: Keys::default(),
        };
        fs::write(terminal.config(), DEFAULT).unwrap();
        terminal
    }

    fn config(&self) -> PathBuf {
        self.directory.path().join("config.toml")
    }

    fn type_in(&self, lines: &str, hidden: &[&str]) -> JoinHandle<Outcome> {
        let (keys, config) = (self.keys.clone(), self.config());
        let mut input = BufReader::new(Cursor::new(lines.to_owned()));
        let mut hidden: VecDeque<String> = hidden.iter().map(|line| line.to_string()).collect();
        tokio::spawn(async move {
            let mut output = Vec::new();
            let read_hidden = || {
                hidden
                    .pop_front()
                    .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
            };
            let mut terminal = dialogue::Terminal::new(&mut input, &mut output, read_hidden);
            let result = setup::run(&keys, &config, &mut terminal).await;
            (result, String::from_utf8(output).unwrap())
        })
    }

    fn assert_untouched(&self) {
        assert_eq!(fs::read_to_string(self.config()).unwrap(), DEFAULT);
        assert_eq!(self.keys.entry(), None);
    }
}

fn error(outcome: Outcome) -> String {
    format!("{:#}", outcome.0.unwrap_err())
}

#[tokio::test(start_paused = true)]
async fn the_whole_way_to_a_login() {
    let _german = speak(Language::De);
    let terminal = Terminal::new();
    let hass = FakeHass::start().await;
    let lines = format!("\nhomeassistant\nhttp://me:pw@ha\n {} \n", hass.url());
    let running = terminal.type_in(&lines, &["", "zwei teile", " token-neu "]);

    let mut peer = hass.accept().await;
    let token = peer.token().await;
    assert_eq!(token, "token-neu");
    // Nothing is stored before Home Assistant has accepted it.
    terminal.assert_untouched();
    peer.accept_token().await;
    // Nothing else is asked for and nothing is switched.
    assert!(peer.is_closed().await);

    let (result, output) = running.await.unwrap();
    assert_eq!(result.unwrap(), hass.url());
    let stored = terminal.keys.entry().unwrap();
    assert_eq!(stored, entry(&hass.url(), "token-neu"));
    let config = fs::read_to_string(terminal.config()).unwrap();
    assert_eq!(parse(&config).unwrap().home.unwrap().url, Some(hass.url()));
    assert!(!terminal.config().with_extension("toml.bak").exists());

    assert!(output.contains("Langlebige Zugriffstoken"), "{output}");
    assert!(output.contains("unverschlüsselt"), "{output}");
    assert!(output.contains("2026.1.0"), "{output}");
    assert_eq!(output.matches("muss mit http://").count(), 2, "{output}");
    assert_eq!(output.matches("Benutzernamen und kein").count(), 1);
    let question = format!("Token für {} (unsichtbar", hass.url());
    assert_eq!(output.matches(&question).count(), 3, "{output}");
    assert!(!output.contains("token-neu"), "{output}");
    assert!(!output.contains("zwei teile"), "{output}");
}

#[tokio::test(start_paused = true)]
async fn the_terminal_shows_exactly_this() {
    let english = include_str!("../fixtures/setup-home-assistant.en.txt");
    assert_eq!(screen(Language::En).await, english);
    let german = include_str!("../fixtures/setup-home-assistant.txt");
    assert_eq!(screen(Language::De).await, german);
}

/// Everything that is on the screen, and the errors that say what to do.
async fn screen(language: Language) -> String {
    let _language = speak(language);
    let terminal = Terminal::new();
    let hass = FakeHass::start().await;
    let mut shown = String::new();
    let mut note = |(result, output): Outcome| {
        let end = match result {
            Ok(address) => format!("-> {address}"),
            Err(error) => fl!("error", reason = format!("{error:#}")),
        };
        shown += &format!("{output}{end}\n=====\n");
    };
    note(terminal.type_in("abc\n", &[]).await.unwrap());
    note(terminal.type_in("http://127.0.0.1:1", &[]).await.unwrap());
    let closed = terminal.type_in("http://127.0.0.1:1", &["x"]);
    note(closed.await.unwrap());

    let running = terminal.type_in(&hass.url(), &["token-neu"]);
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    note(running.await.unwrap());

    let running = terminal.type_in(&hass.url(), &["", "token-neu"]);
    hass.accept().await.authenticate().await;
    note(running.await.unwrap());
    // Now there is a default.
    note(terminal.type_in("", &[]).await.unwrap());
    shown.replace(&hass.url(), "http://ha:8123")
}

#[tokio::test(start_paused = true)]
async fn the_configured_address_is_the_default() {
    let _german = speak(Language::De);
    let terminal = Terminal::new();
    let hass = FakeHass::start().await;
    let config = format!(
        "[[page]]\nname = \"a\"\n\n[home] # Haus\nurl = \"{}\" # alt\nlights = [\"light.a\"]\n",
        hass.url()
    );
    fs::write(terminal.config(), &config).unwrap();
    let running = terminal.type_in("\n", &["token-neu"]);
    hass.accept().await.authenticate().await;
    let (result, output) = running.await.unwrap();
    assert_eq!(result.unwrap(), hass.url());
    assert!(output.contains(&format!("Eingabetaste für {}", hass.url())));
    assert_eq!(fs::read_to_string(terminal.config()).unwrap(), config);
}

#[tokio::test(start_paused = true)]
async fn every_failure_has_its_own_explanation_and_changes_nothing() {
    let _german = speak(Language::De);
    let terminal = Terminal::new();
    let hass = FakeHass::start().await;
    let address = hass.url();
    let start = || terminal.type_in(&address, &["token-neu"]);

    let running = start();
    let mut peer = hass.accept().await;
    peer.token().await;
    peer.reject_token().await;
    let rejected = error(running.await.unwrap());
    assert!(rejected.contains("Token abgelehnt"), "{rejected}");
    assert!(!rejected.contains("token-"), "{rejected}");

    let running = start();
    hass.accept_http(404).await;
    let other = error(running.await.unwrap());
    assert!(other.contains("kein Home Assistant"), "{other}");

    // Something that speaks WebSocket, but nothing else.
    let running = start();
    let mut peer = hass.accept().await;
    peer.send_text("{\"type\":\"hello\"}".into()).await;
    assert_eq!(
        error(running.await.unwrap())
            .matches("kein Home Assistant")
            .count(),
        1
    );

    let encrypted = address.replace("http://", "https://");
    let running = terminal.type_in(&encrypted, &["token-neu"]);
    let mut stream = hass.accept_raw().await;
    stream.write_all(b"HTTP/1.1 400 X\r\n\r\n").await.unwrap();
    let tls = error(running.await.unwrap());
    assert!(tls.contains("http:// statt https://"), "{tls}");

    let running = start();
    let _silent = hass.accept_raw().await;
    let silent = error(running.await.unwrap());
    assert!(silent.contains("antwortet nicht"), "{silent}");

    drop(hass);
    let unreachable = error(start().await.unwrap());
    assert!(unreachable.contains("nicht erreichbar"), "{unreachable}");
    terminal.assert_untouched();
}

#[tokio::test(start_paused = true)]
async fn whatever_would_fail_at_the_end_fails_first() {
    let _german = speak(Language::De);
    let terminal = Terminal::new();
    for (lines, hidden) in [
        ("", &[][..]),
        ("http://127.0.0.1:1\n", &[]),
        ("abc\n", &["x"]),
    ] {
        let aborted = error(terminal.type_in(lines, hidden).await.unwrap());
        assert!(aborted.contains("Abgebrochen"), "{aborted}");
    }
    terminal.keys.lock(true);
    let locked = error(
        terminal
            .type_in("http://127.0.0.1:1", &["x"])
            .await
            .unwrap(),
    );
    assert!(locked.contains("gesperrt"), "{locked}");
    terminal.keys.lock(false);
    terminal.assert_untouched();

    fs::write(terminal.config(), "[[page]\n").unwrap();
    let invalid = error(
        terminal
            .type_in("http://127.0.0.1:1", &["x"])
            .await
            .unwrap(),
    );
    assert!(invalid.contains("Zeile 1"), "{invalid}");
}

/// Such as in the configuration of somebody else.
#[tokio::test(start_paused = true)]
async fn an_address_cannot_disguise_itself_in_the_terminal() {
    let _german = speak(Language::De);
    let hass = FakeHass::start().await;
    for address in disguises(&hass.url()) {
        let terminal = Terminal::new();
        let mut config = parse(DEFAULT).unwrap();
        config.home.get_or_insert_default().url = Some(address.clone());
        let quoted = serde_json::to_string(&address).unwrap();
        let text = format!("{DEFAULT}\n[home]\nurl = {quoted}\n");
        assert_eq!(parse(&text).unwrap(), config);
        fs::write(terminal.config(), text).unwrap();

        let running = terminal.type_in("\n", &["token-neu"]);
        hass.accept().await.authenticate().await;
        let (result, output) = running.await.unwrap();
        let is_strange = |char: char| char.is_control() && char != '\n' || char == '\u{202e}';
        assert!(!output.contains(is_strange), "{output:?}");
        assert!(!output.contains("192.168.1.20:8123)"), "{output:?}");
        let offered = format!("Eingabetaste für {})", hass.url());
        assert!(output.contains(&offered), "{output:?}");
        let asked = format!("Token für {} (", hass.url());
        assert!(output.contains(&asked), "{output:?}");
        // And whoever accepts it gets the plain one.
        assert_eq!(result.unwrap(), hass.url());
        let config = fs::read_to_string(terminal.config()).unwrap();
        assert_eq!(parse(&config).unwrap().home.unwrap().url, Some(hass.url()));
    }
}
