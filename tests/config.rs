use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_channel::{Receiver, TryRecvError};
use ledgedeck::backoff::Backoff;
use ledgedeck::config::{self, Action, Config, ConfigError, default_text, parse, watch};
use ledgedeck::i18n::{Language, speak};
use ledgedeck::state::Event;

fn page_with_keys(count: usize) -> String {
    let mut text = String::from("[[page]]\nname = \"Test\"\n");
    for index in 0..count {
        text.push_str(&format!(
            "[[page.key]]\nlabel = \"K{index}\"\nicon = \"x\"\naction = {{ type = \"hide-deck\" }}\n"
        ));
    }
    text
}

fn with_action(action: &str) -> String {
    format!(
        "[[page]]\nname = \"Test\"\n[[page.key]]\nlabel = \"K\"\nicon = \"x\"\naction = {action}\n"
    )
}

fn launch_with_empty_command() -> String {
    with_action("{ type = \"launch\", command = [] }")
}

fn error(text: &str) -> ConfigError {
    parse(text).unwrap_err()
}

/// What makes sense for everybody. Nothing here may need a program that is only
/// recommended: its key would fail.
#[test]
fn a_new_configuration_has_a_few_keys_in_the_language_of_the_program() {
    for (language, own) in [
        (Language::En, ["Hide deck", "Settings"]),
        (Language::De, ["Deck ausblenden", "Einstellungen"]),
    ] {
        let config = parse(default_text(language)).unwrap();
        assert_eq!(config.discord_client_id, None);
        assert_eq!(config.home, None);
        let pages: Vec<(&str, Vec<&str>)> = config
            .pages
            .iter()
            .map(|page| {
                let labels = page.keys.iter().map(|key| key.label.as_str());
                (page.name.as_str(), labels.collect())
            })
            .collect();
        let apps = ["Firefox", "Discord", "Steam", "OBS", "Kitty", "Dolphin"];
        let workspaces = ["Workspace 1", "Workspace 2", "Workspace 3"];
        assert_eq!(
            pages,
            [
                ("Apps", apps.to_vec()),
                ("System", [&workspaces[..], &own].concat())
            ]
        );
        for key in &config.pages[0].keys {
            let Action::Launch { command } = &key.action else {
                panic!("{} is not a launch key", key.label);
            };
            assert_ne!(command[0], "uwsm");
        }
        assert_eq!(config.pages[1].keys[3].action, Action::HideDeck);
        assert_eq!(config.pages[1].keys[4].action, Action::Settings);
    }
}

/// Without the names and comments they are the same, down to every line. The
/// examples in the comments count as well.
#[test]
fn both_new_configurations_differ_in_names_and_comments_only() {
    let bare = |language| {
        let mut config = parse(default_text(language)).unwrap();
        for page in &mut config.pages {
            page.name.clear();
            page.keys.iter_mut().for_each(|key| key.label.clear());
        }
        config
    };
    assert_eq!(bare(Language::En), bare(Language::De));

    let is_name = |line: &str| line.starts_with("label = ") || line.starts_with("name = ");
    let lines = |language| -> Vec<&str> {
        let lines = default_text(language).lines();
        let settings = lines.filter(|line| !line.starts_with('#'));
        settings
            .map(|line| if is_name(line) { "" } else { line })
            .collect()
    };
    assert_eq!(lines(Language::En), lines(Language::De));

    for language in [Language::En, Language::De] {
        let text = default_text(language);
        let (_, examples) = text.split_once("\n# [discord]\n").unwrap();
        let is_example = |line: &&str| {
            let starts = [
                "[",
                "]",
                "\"",
                "  \"",
                "url = ",
                "entities = ",
                "client_id = ",
            ];
            starts.iter().any(|start| line.starts_with(start))
        };
        let lines = examples.lines().filter_map(|line| line.strip_prefix("# "));
        let examples: Vec<_> = lines.filter(is_example).collect();
        let whole = format!("{text}\n[discord]\n{}\n", examples.join("\n"));
        let config = parse(&whole).unwrap();
        assert!(config.discord_client_id.is_some());
        let home = config.home.unwrap();
        assert_eq!((home.entities.len(), home.names.len()), (3, 1));
        assert!(home.entities.contains(home.names.keys().next().unwrap()));
    }
}

#[test]
fn reads_every_action_discord_and_home() {
    let text = r#"
[[page]]
name = "P"

[[page.key]]
label = "A"
icon = "a"
action = { type = "launch", command = ["kitty", "-e", "btop"] }

[[page.key]]
label = "B"
icon = "b"
hold = true
action = { type = "run", command = ["noctalia", "msg", "session", "lock"] }

[[page.key]]
label = "C"
icon = "c"
action = { type = "workspace", name = "gaming" }

[[page.key]]
label = "D"
icon = "d"
action = { type = "hide-deck" }

[[page.key]]
label = "E"
icon = "e"
action = { type = "settings" }

[discord]
client_id = "123456789012345678"

[home]
url = "http://ha.local:8123"
climate = ["climate.a"]
lights = ["light.a", "light.b"]
"#;
    let config = parse(text).unwrap();
    let keys = &config.pages[0].keys;
    let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        keys[0].action,
        Action::Launch {
            command: strings(&["kitty", "-e", "btop"])
        }
    );
    assert!(!keys[0].hold);
    assert_eq!(
        keys[1].action,
        Action::Run {
            command: strings(&["noctalia", "msg", "session", "lock"])
        }
    );
    assert!(keys[1].hold);
    assert_eq!(
        keys[2].action,
        Action::Workspace {
            name: "gaming".into()
        }
    );
    assert_eq!(keys[3].action, Action::HideDeck);
    assert_eq!(keys[4].action, Action::Settings);
    assert_eq!(
        config.discord_client_id.as_deref(),
        Some("123456789012345678")
    );
    let home = config.home.unwrap();
    assert_eq!(home.url.as_deref(), Some("http://ha.local:8123"));
    assert_eq!(home.entities, strings(&["climate.a", "light.a", "light.b"]));
}

#[test]
fn wrong_type_reports_its_line() {
    assert_eq!(error("[[page]]\nname = 3").line, Some(2));
}

#[test]
fn syntax_error_reports_line_in_german() {
    let _german = speak(Language::De);
    let err = error("[[page]]\nname = \"Apps\nx = 1\n");
    assert_eq!(err.line, Some(2));
    assert!(err.reason.contains("Anführungszeichen"), "{}", err.reason);
}

#[test]
fn duplicate_entry_is_named_in_german() {
    let _german = speak(Language::De);
    let err = error("[[page]]\nname = \"a\"\nname = \"b\"\n");
    assert_eq!(err.line, Some(3));
    assert!(err.reason.contains("doppelt"), "{}", err.reason);
}

#[test]
fn page_limit_is_18_keys() {
    let _german = speak(Language::De);
    assert!(parse(&page_with_keys(18)).is_ok());
    let err = error(&page_with_keys(19));
    assert!(err.reason.contains("höchstens 18"), "{}", err.reason);
    // Two header lines, then four lines per key: the 19th key starts on line 75.
    assert_eq!(err.line, Some(75));
}

#[test]
fn empty_commands_and_workspace_names_are_rejected() {
    assert!(parse(&launch_with_empty_command()).is_err());
    for action in [
        "{ type = \"run\", command = [] }",
        "{ type = \"launch\", command = [\"  \"] }",
        "{ type = \"workspace\", name = \"\" }",
    ] {
        assert_eq!(error(&with_action(action)).line, Some(6), "{action}");
    }
}

#[test]
fn unknown_fields_are_errors() {
    let _german = speak(Language::De);
    let cases = [
        ("colour = 1\n[[page]]\nname = \"a\"\n", "colour", 1),
        ("[[page]]\nname = \"a\"\nkeys = []\n", "keys", 3),
        (
            "[[page]]\nname = \"a\"\n[[page.key]]\nlabel = \"a\"\nicon = \"a\"\nhodl = true\naction = { type = \"hide-deck\" }\n",
            "hodl",
            6,
        ),
        (
            "[[page]]\nname = \"a\"\n[discord]\nsecret = \"x\"\n",
            "secret",
            4,
        ),
        (
            "[[page]]\nname = \"a\"\n[home]\nurl = \"u\"\nlight = []\n",
            "light",
            5,
        ),
    ];
    for (text, field, line) in cases {
        let err = error(text);
        assert!(err.reason.contains(&format!("„{field}“")), "{}", err.reason);
        assert_eq!(err.line, Some(line), "{field}");
    }
    let err = error(&with_action("{ type = \"hide-deck\", command = [\"x\"] }"));
    assert!(err.reason.contains("„command“"), "{}", err.reason);
}

#[test]
fn missing_and_wrong_values_are_explained() {
    let _german = speak(Language::De);
    for (text, needle) in [
        ("", "keine Seite"),
        ("[[page]]\n", "„name“ fehlt"),
        (
            "[[page]]\nname = \"a\"\n[[page.key]]\nlabel = \"a\"\n",
            "„icon“ fehlt",
        ),
        ("[[page]]\nname = \"a\"\n[discord]\n", "„client_id“ fehlt"),
    ] {
        let err = error(text);
        assert!(err.reason.contains(needle), "{}", err.reason);
    }
    let err = error(&with_action("{ type = \"open\" }"));
    assert!(err.reason.contains("hide-deck, settings"), "{}", err.reason);
    assert_eq!(err.line, Some(6));
}

#[test]
fn the_address_of_home_assistant_is_checked() {
    let _german = speak(Language::De);
    let home = |url: &str| format!("[[page]]\nname = \"a\"\n[home]\nurl = \"{url}\"\n");
    for (url, needle) in [
        ("http://me:geheim@ha.local:8123", "Benutzernamen"),
        ("https://geheim@ha.local", "Benutzernamen"),
        ("ha.local:8123", "http://"),
    ] {
        let err = error(&home(url));
        assert_eq!(err.line, Some(4));
        assert!(err.reason.contains(needle), "{}", err.reason);
        assert!(!err.reason.contains("geheim"), "{}", err.reason);
    }
    // Devices can be chosen before the setup enters the address.
    let text = "[[page]]\nname = \"a\"\n[home]\nlights = [\"light.a\"]\n";
    let home = parse(text).unwrap().home.unwrap();
    assert_eq!((home.url, home.entities.len()), (None, 1));
}

#[test]
fn devices_stand_in_the_list_for_their_kind() {
    let _german = speak(Language::De);
    let home = |entries: &str| format!("[[page]]\nname = \"a\"\n[home]\n{entries}\n");
    for (entries, line, needles) in [
        (
            "lights = [\n  \"light.a\",\n  \"switch.b\",\n]",
            6,
            ["„switch.b“", "„light.“"],
        ),
        ("climate = [\"light.a\"]", 4, ["„light.a“", "„climate.“"]),
        (
            "sensors = [\"binary_sensor.a\"]",
            4,
            ["„binary_sensor.a“", "„sensor.“"],
        ),
        ("lights = [\"wohnzimmer\"]", 4, ["„wohnzimmer“", "„light.“"]),
        ("lights = [\"light.\"]", 4, ["„light.“", "lights"]),
    ] {
        let err = error(&home(entries));
        assert_eq!(err.line, Some(line), "{entries}: {}", err.reason);
        for needle in needles {
            assert!(err.reason.contains(needle), "{entries}: {}", err.reason);
        }
    }
}

fn with_home(entries: &str) -> String {
    format!("[[page]]\nname = \"a\"\n[home]\n{entries}\n")
}

fn entities(entries: &str) -> Vec<String> {
    parse(&with_home(entries)).unwrap().home.unwrap().entities
}

#[test]
fn separate_lists_become_one_in_a_fixed_order() {
    let lists = [
        "sensors = [\"sensor.a\"]",
        "lights = [\"light.b\", \"light.a\", \"light.b\"]",
        "climate = [\"climate.a\"]",
    ];
    assert_eq!(
        entities(&lists.join("\n")),
        // An entity that stands there twice is shown once.
        ["climate.a", "light.b", "light.a", "sensor.a"]
    );
    assert!(entities("").is_empty());
}

#[test]
fn entities_can_have_any_order() {
    let mixed = "entities = [\"sensor.a\", \"light.a\", \"climate.a\", \"sensor.b\"]";
    assert_eq!(
        entities(mixed),
        ["sensor.a", "light.a", "climate.a", "sensor.b"]
    );
    assert!(entities("entities = []").is_empty());
}

#[test]
fn unusable_entities_are_explained() {
    let _german = speak(Language::De);
    for (entries, line, needles) in [
        (
            "entities = [\"light.a\"]\nlights = []",
            5,
            ["„lights“", "„entities“"],
        ),
        (
            "sensors = [\"sensor.a\"]\nurl = \"http://ha\"\nentities = []",
            4,
            ["„sensors“", "„entities“"],
        ),
        (
            "entities = [\n  \"light.a\",\n  \"switch.b\",\n]",
            6,
            ["„switch.b“", "„climate.“, „light.“ oder „sensor.“"],
        ),
        ("entities = [\"light.\"]", 4, ["„light.“", "beginnt mit"]),
        (
            "entities = [\"wohnzimmer\"]",
            4,
            ["„wohnzimmer“", "beginnt mit"],
        ),
        (
            "entities = [\n  \"light.a\",\n  \"sensor.a\",\n  \"light.a\",\n]",
            7,
            ["„light.a“", "doppelt"],
        ),
        ("entities = \"light.a\"", 4, ["„entities“", "Liste"]),
        ("entities = [3]", 4, ["„entities“", "Text"]),
    ] {
        let err = error(&with_home(entries));
        assert_eq!(err.line, Some(line), "{entries}: {}", err.reason);
        for needle in needles {
            assert!(err.reason.contains(needle), "{entries}: {}", err.reason);
        }
        // That command needs a valid file itself.
        assert!(!err.reason.contains("ha list"), "{}", err.reason);
    }
}

fn named(names: &str) -> String {
    format!(
        "[[page]]\nname = \"a\"\n[home]\nclimate = [\"climate.a\"]\nlights = [\"light.a\"]\nsensors = [\"sensor.a\"]\n[home.names]\n{names}"
    )
}

#[test]
fn devices_can_have_names_of_their_own() {
    let longest = "ß".repeat(40);
    let text = format!("\"sensor.a\" = \" Bad \"\n\"climate.a\" = \"{longest}\"\n");
    let names = parse(&named(&text)).unwrap().home.unwrap().names;
    let expected = [("sensor.a", "Bad"), ("climate.a", longest.as_str())];
    assert_eq!(
        names,
        expected.map(|(id, name)| (id.into(), name.into())).into()
    );
    assert!(parse(&named("")).unwrap().home.unwrap().names.is_empty());
    let without = "[[page]]\nname = \"a\"\n[home]\n";
    assert!(parse(without).unwrap().home.unwrap().names.is_empty());
}

/// Such as after a device has been taken from its list. The name is still there
/// when the device comes back, and one that is not valid does no harm.
#[test]
fn names_without_a_device_wait_for_it_with_one_warning() {
    static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    struct Log;
    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            LOG.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(|| Log)
        .finish();
    let text = format!(
        "\"light.z\" = \" Z \"\n\"light.a\" = \"Decke\"\n\"sensor.b\" = \"\"\n\"sensor.c\" = 3\n\
         \"sensor.d\" = \"{}\"\n",
        "x".repeat(41)
    );
    let config = tracing::subscriber::with_default(subscriber, || {
        parse(&named("\"light.a\" = \"Decke\"")).unwrap();
        assert!(LOG.lock().unwrap().is_empty());
        parse(&named(&text)).unwrap()
    });
    let expected = [("light.a", "Decke"), ("light.z", "Z")];
    assert_eq!(
        config.home.unwrap().names,
        expected.map(|(id, name)| (id.into(), name.into())).into()
    );
    let log = String::from_utf8(LOG.lock().unwrap().clone()).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(
        log.contains("WARN") && log.contains("light.z, sensor.b, sensor.c, sensor.d"),
        "{log}"
    );
}

#[test]
fn unusable_names_are_explained() {
    let _german = speak(Language::De);
    let long = format!("\"light.a\" = \"{}\"", "ß".repeat(41));
    for (names, line, needle) in [
        ("\"light.a\" = \"\"", 8, "leer"),
        ("\"light.a\" = \"A\"\n\"sensor.a\" = \" \"", 9, "leer"),
        // The first one in the file, not in the alphabet.
        ("\"sensor.a\" = \"\"\n\"light.a\" = \"\"", 8, "„sensor.a“"),
        ("\"light.a\" = 3", 8, "Text"),
        // Without quotes the dot makes a section of it.
        ("light.a = \"A\"", 8, "Anführungszeichen"),
        (long.as_str(), 8, "höchstens 40 Zeichen"),
    ] {
        let err = error(&named(names));
        assert_eq!(err.line, Some(line), "{names}: {}", err.reason);
        assert!(err.reason.contains(needle), "{names}: {}", err.reason);
    }
    let err = error("[[page]]\nname = \"a\"\n[home]\nnames = \"x\"\n");
    assert_eq!(err.line, Some(4));
}

#[test]
fn backoff_doubles_up_to_30_seconds() {
    let mut backoff = Backoff::new();
    let mut delays =
        |count: usize| -> Vec<u64> { (0..count).map(|_| backoff.next().as_secs()).collect() };
    assert_eq!(delays(7), [1, 2, 4, 8, 16, 30, 30]);
    backoff.reset();
    assert_eq!(backoff.next(), Duration::from_secs(1));
}

/// Blocks until the watcher delivers; the deadline only turns a hang into a failure.
fn next(rx: &Receiver<Event>) -> Result<Option<Result<Config, ConfigError>>, ()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match rx.try_recv() {
            Ok(Event::Config(result)) => return Ok(Some(result)),
            Ok(other) => panic!("{other:?}"),
            Err(TryRecvError::Closed) => return Ok(None),
            Err(TryRecvError::Empty) if Instant::now() > deadline => return Err(()),
            Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

fn save_by_rename(path: &Path, text: &str) {
    let temp = path.with_extension("tmp");
    fs::write(&temp, text).unwrap();
    fs::rename(&temp, path).unwrap();
}

#[test]
fn watch_keeps_last_valid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, page_with_keys(1)).unwrap();
    let (tx, rx) = async_channel::unbounded();
    let guard = watch(path.clone(), tx).unwrap();

    let first = next(&rx).unwrap().unwrap().unwrap();
    assert_eq!(first.pages[0].keys.len(), 1);

    // In one step: writing in place could be seen half done as well.
    save_by_rename(&path, "[[page]]\nname = \"Te");
    assert!(next(&rx).unwrap().unwrap().is_err());

    save_by_rename(&path, &page_with_keys(2));
    let last = next(&rx).unwrap().unwrap().unwrap();
    assert_eq!(last.pages[0].keys.len(), 2);

    drop(guard);
    assert_eq!(next(&rx), Ok(None), "no further events");
}

/// The number of keys in the next version that has this many.
fn wait_for_keys(rx: &Receiver<Event>, count: usize) {
    loop {
        let version = next(rx).expect("not noticed").expect("closed");
        if version.is_ok_and(|config| config.pages[0].keys.len() == count) {
            return;
        }
    }
}

/// Such as from a repository of dotfiles, possibly in several steps.
#[test]
fn watch_follows_symbolic_links() {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let dir = dir.path().join(name);
        fs::create_dir(&dir).unwrap();
        dir
    };
    let (config, links, first, second) = (make("c"), make("l"), make("1"), make("2"));
    let path = config.join("config.toml");
    let target = first.join("deck.toml");
    fs::write(&target, page_with_keys(1)).unwrap();
    symlink("../1/deck.toml", links.join("link.toml")).unwrap();
    symlink(links.join("link.toml"), &path).unwrap();
    let (tx, rx) = async_channel::unbounded();
    let _guard = watch(path.clone(), tx).unwrap();
    wait_for_keys(&rx, 1);

    fs::write(&target, page_with_keys(2)).unwrap();
    wait_for_keys(&rx, 2);
    save_by_rename(&target, &page_with_keys(3));
    wait_for_keys(&rx, 3);

    // The link in the middle leads elsewhere, and then that file changes.
    let other = second.join("other.toml");
    fs::write(&other, page_with_keys(4)).unwrap();
    let new = links.join("new");
    symlink(&other, &new).unwrap();
    fs::rename(&new, links.join("link.toml")).unwrap();
    wait_for_keys(&rx, 4);
    save_by_rename(&other, &page_with_keys(5));
    wait_for_keys(&rx, 5);

    // An ordinary file instead of the link.
    save_by_rename(&path, &page_with_keys(6));
    wait_for_keys(&rx, 6);
    fs::write(&path, page_with_keys(7)).unwrap();
    wait_for_keys(&rx, 7);
}

#[test]
fn watch_waits_for_a_file_that_does_not_exist_yet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let (tx, rx) = async_channel::unbounded();
    let _guard = watch(path.clone(), tx).unwrap();
    save_by_rename(&path, &page_with_keys(3));
    let config = next(&rx).unwrap().unwrap().unwrap();
    assert_eq!(config.pages[0].keys.len(), 3);
}

#[test]
fn a_new_file_is_in_the_language_of_the_program_and_stays_like_that() {
    let [en, de] = [Language::En, Language::De];
    for (first, later) in [(en, de), (de, en)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledgedeck/config.toml");
        let text = default_text(first);
        for language in [first, later] {
            let _language = speak(language);
            let config = config::load_or_create(&path).unwrap().unwrap();
            assert_eq!(config, parse(text).unwrap());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
    }
}

#[test]
fn a_file_of_the_user_is_never_overwritten() {
    for language in [Language::En, Language::De] {
        let _language = speak(language);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for text in [page_with_keys(1).as_str(), "broken = ", ""] {
            fs::write(&path, text).unwrap();
            let loaded = config::load_or_create(&path).unwrap();
            assert_eq!(loaded, parse(text));
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
    }
}
