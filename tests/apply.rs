//! Changes to an existing `config.toml`, as the settings window makes them.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use ledgedeck::config::{
    Action, Applied, ApplyError, Backup, Config, Home, Key, Page, apply, create, default_text,
    has_backup, parse, restore, restore_backup, validate,
};
use ledgedeck::i18n::{Language, speak};
use tempfile::TempDir;

const LISTS: &str = include_str!("fixtures/separate-lists.toml");
const DEFAULT: &str = default_text(Language::De);

struct File {
    directory: TempDir,
    path: PathBuf,
}

impl File {
    fn new(text: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, text).unwrap();
        Self { directory, path }
    }

    fn text(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(self.directory.path()).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

/// The text after the change, which has been read back by `apply`.
fn changed(text: &str, change: impl FnOnce(&mut Config)) -> String {
    let file = File::new(text);
    let before = parse(text).unwrap();
    let mut after = before.clone();
    change(&mut after);
    let applied = apply(&file.path, &before, &after, Backup::None)
        .unwrap_or_else(|error| panic!("{error}\n{text}"));
    let new = file.text();
    assert_eq!(parse(&new).unwrap(), after);
    assert_eq!(file.names(), ["config.toml"]);
    let expected = Applied {
        config: after,
        before: text.to_owned(),
        after: new,
    };
    assert_eq!(applied, expected);
    expected.after
}

#[track_caller]
fn check(text: &str, change: impl FnOnce(&mut Config), expected: &str) {
    let new = changed(text, change);
    assert!(new == expected, "is:\n{new}\nshould be:\n{expected}");
}

fn key(label: &str) -> Key {
    Key {
        label: label.into(),
        icon: "x".into(),
        hold: false,
        action: Action::HideDeck,
    }
}

fn home(config: &mut Config) -> &mut Home {
    config.home.as_mut().unwrap()
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}

/// Every kind of comment that may stand around keys.
const PAGES: &str = r#"# Meine Tasten
# Stand: Dezember

# Seite für den Alltag
[[page]]
name = "Eins" # die erste

# === Internet ===

# der Browser
[[page.key]]
label  =  'A'   # Name
# aus dem Thema
icon = "a"
action = { type = "launch", command = ["a", "-x"] } # Start
# hold = true

[[page.key]] # zweite
label = "B"
icon = "b"
action.type = "run"
action.command = [
  "b", # Programm
  # laut
  "-v",
]

# === Spiele ===

# gern gespielt
[[page.key]]
label = "C"
icon = "c"
[page.key.action]
# Bereich
type = "workspace"
name = "gaming"

# Zweite Seite
[[page]]
name = "Zwei"

[[page.key]]
label = "D"
icon = "d"
hold = true
action = { type = "hide-deck" }

# [discord]
# client_id = "1"
"#;

const A: &str = r#"
# der Browser
[[page.key]]
label  =  'A'   # Name
# aus dem Thema
icon = "a"
action = { type = "launch", command = ["a", "-x"] } # Start
# hold = true
"#;

const B: &str = r#"
[[page.key]] # zweite
label = "B"
icon = "b"
action.type = "run"
action.command = [
  "b", # Programm
  # laut
  "-v",
]
"#;

const C: &str = r#"
# gern gespielt
[[page.key]]
label = "C"
icon = "c"
[page.key.action]
# Bereich
type = "workspace"
name = "gaming"
"#;

const D: &str = r#"
[[page.key]]
label = "D"
icon = "d"
hold = true
action = { type = "hide-deck" }
"#;

const NEW: &str = r#"
[[page.key]]
label = "N"
icon = "x"
action = { type = "hide-deck" }
"#;

fn without(text: &str, part: &str) -> String {
    assert_eq!(text.matches(part).count(), 1, "{part}");
    text.replacen(part, "", 1)
}

fn before(text: &str, place: &str, part: &str) -> String {
    assert_eq!(text.matches(place).count(), 1, "{place}");
    text.replacen(place, &format!("{part}{place}"), 1)
}

#[test]
fn the_same_configuration_is_not_written() {
    let file = File::new(PAGES);
    let written = || fs::metadata(&file.path).unwrap().modified().unwrap();
    let (config, time) = (parse(PAGES).unwrap(), written());
    let applied = apply(&file.path, &config, &config, Backup::First).unwrap();
    assert_eq!(applied.config, config);
    assert_eq!(
        (applied.before.as_str(), applied.after.as_str()),
        (PAGES, PAGES)
    );
    assert_eq!((file.text().as_str(), written()), (PAGES, time));
    assert_eq!(file.names(), ["config.toml"], "and there is no backup");
}

#[test]
fn a_changed_key_keeps_its_comments_and_other_fields() {
    let first =
        |change: fn(&mut Key)| move |config: &mut Config| change(&mut config.pages[0].keys[0]);
    check(
        PAGES,
        first(|key| key.label = "Käse \"1\"".into()),
        &PAGES.replace("'A'", "'Käse \"1\"'"),
    );
    check(
        PAGES,
        first(|key| key.icon = "neu".into()),
        &PAGES.replace("icon = \"a\"", "icon = \"neu\""),
    );
    check(
        PAGES,
        first(|key| key.hold = true),
        &PAGES.replace("# Start\n", "# Start\nhold = true\n"),
    );
    check(
        PAGES,
        |config| config.pages[1].keys[0].hold = false,
        &PAGES.replace("\nhold = true\n", "\nhold = false\n"),
    );
    check(
        PAGES,
        first(|key| key.action = Action::HideDeck),
        &PAGES.replace(
            "{ type = \"launch\", command = [\"a\", \"-x\"] }",
            "{ type = \"hide-deck\" }",
        ),
    );
    check(
        PAGES,
        first(|key| key.action = Action::Workspace { name: "7".into() }),
        &PAGES.replace(
            "{ type = \"launch\", command = [\"a\", \"-x\"] }",
            "{ type = \"workspace\", name = \"7\" }",
        ),
    );
    check(
        PAGES,
        |config| {
            config.pages[1].keys[0].action = Action::Run {
                command: words(&["d", "e f"]),
            }
        },
        &PAGES.replace(
            "hold = true\naction = { type = \"hide-deck\" }",
            "hold = true\naction = { type = \"run\", command = [\"d\", \"e f\"] }",
        ),
    );
}

#[test]
fn a_changed_command_keeps_the_words_that_are_still_there() {
    let command = |command: &[&str]| {
        let command = words(command);
        |config: &mut Config| config.pages[0].keys[1].action = Action::Run { command }
    };
    check(
        PAGES,
        command(&["b", "-v", "-w"]),
        &PAGES.replace("  \"-v\",\n", "  \"-v\",\n  \"-w\",\n"),
    );
    check(
        PAGES,
        command(&["c", "-v"]),
        &PAGES.replace("  \"b\", # Pro", "  \"c\", # Pro"),
    );
    check(
        PAGES,
        command(&["b"]),
        &PAGES.replace("  # laut\n  \"-v\",\n", ""),
    );
    check(
        PAGES,
        |config| {
            config.pages[0].keys[0].action = Action::Launch {
                command: words(&["a", "-y", "-x"]),
            }
        },
        &PAGES.replace("[\"a\", \"-x\"]", "[\"a\", \"-y\", \"-x\"]"),
    );
}

#[test]
fn an_action_in_a_section_of_its_own_can_change_its_kind() {
    check(
        PAGES,
        |config| config.pages[0].keys[2].action = Action::Settings,
        &PAGES.replace(
            "type = \"workspace\"\nname = \"gaming\"\n",
            "type = \"settings\"\n",
        ),
    );
    check(
        PAGES,
        |config| {
            config.pages[0].keys[1].action = Action::Workspace { name: "1".into() };
        },
        &PAGES.replace(
            "\"run\"\naction.command = [\n  \"b\", # Programm\n  # laut\n  \"-v\",\n]\n",
            "\"workspace\"\naction.name = \"1\"\n",
        ),
    );
}

/// It says something about the key, which is still there.
#[test]
fn a_comment_on_a_field_that_goes_is_kept_above_the_key() {
    let text = PAGES
        .replace("  \"-v\",\n]\n", "  \"-v\",\n] # laut\n")
        .replace(
            "name = \"gaming\"\n",
            "# der dritte\nname = \"gaming\" # Spiele\n",
        );
    let without_command = text.replace("[[page.key]] # zweite", "# laut\n[[page.key]] # zweite");
    check(
        &text,
        |config| config.pages[0].keys[1].action = Action::HideDeck,
        &without_command.replace(
            "\"run\"\naction.command = [\n  \"b\", # Programm\n  # laut\n  \"-v\",\n] # laut\n",
            "\"hide-deck\"\n",
        ),
    );
    check(
        &text,
        |config| config.pages[0].keys[2].action = Action::HideDeck,
        &text
            .replace(
                "# gern gespielt\n",
                "# gern gespielt\n# der dritte\n# Spiele\n",
            )
            .replace(
                "\"workspace\"\n# der dritte\nname = \"gaming\" # Spiele\n",
                "\"hide-deck\"\n",
            ),
    );
}

#[test]
fn a_new_key_disturbs_nothing() {
    let insert = |page: usize, index: usize| {
        move |config: &mut Config| config.pages[page].keys.insert(index, key("N"))
    };
    let expected = [
        (0, 0, before(PAGES, "\n# === Internet", NEW)),
        (0, 1, before(PAGES, B, NEW)),
        (0, 3, before(PAGES, "\n# Zweite Seite", NEW)),
        (1, 1, before(PAGES, "\n# [discord]", NEW)),
    ];
    for (page, index, expected) in expected {
        let new = changed(PAGES, insert(page, index));
        if (page, index) == (0, 0) {
            // Below the heading of the key that was the first one or above it.
            assert_eq!(without(&new, NEW), PAGES);
        } else {
            assert!(new == expected, "{page} {index}:\n{new}");
        }
    }
}

#[test]
fn a_deleted_key_takes_only_its_own_comments_along() {
    let delete = |page: usize, index: usize| {
        move |config: &mut Config| {
            config.pages[page].keys.remove(index);
        }
    };
    check(PAGES, delete(0, 0), &without(PAGES, A));
    check(PAGES, delete(0, 1), &without(PAGES, B));
    // The heading stays, although nothing is left below it.
    check(PAGES, delete(0, 2), &without(PAGES, C));
    check(PAGES, delete(1, 0), &without(PAGES, D));
    check(
        PAGES,
        |config| config.pages[0].keys.clear(),
        &without(&without(&without(PAGES, A), B), C),
    );
}

#[test]
fn a_moved_key_keeps_its_text() {
    // The heading between two that change places stays above both.
    check(
        PAGES,
        |config| config.pages[0].keys.swap(1, 2),
        &without(PAGES, B).replace(C, &format!("{C}{B}")),
    );
    check(
        PAGES,
        |config| {
            let key = config.pages[0].keys.remove(0);
            config.pages[0].keys.push(key);
        },
        &without(PAGES, A).replace(C, &format!("{C}{A}")),
    );
    // To another page.
    check(
        PAGES,
        |config| {
            let key = config.pages[0].keys.remove(0);
            config.pages[1].keys.insert(0, key);
        },
        &without(PAGES, A).replace(D, &format!("{A}{D}")),
    );
    check(
        PAGES,
        |config| {
            let key = config.pages[0].keys.remove(2);
            config.pages[1].keys.push(key);
        },
        &without(PAGES, C).replace(D, &format!("{D}{C}")),
    );
    check(
        PAGES,
        |config| {
            let key = config.pages[1].keys.remove(0);
            config.pages[0].keys.insert(1, key);
        },
        &without(PAGES, D).replace(A, &format!("{A}{D}")),
    );
    // Moved and changed at once.
    check(
        PAGES,
        |config| {
            let mut key = config.pages[0].keys.remove(0);
            key.label = "Z".into();
            config.pages[1].keys.push(key);
        },
        &without(PAGES, A).replace(D, &format!("{D}{}", A.replace("'A'", "\"Z\""))),
    );
}

#[test]
fn equal_keys_are_not_mixed_up() {
    let twin =
        "\n# eins\n[[page.key]]\nlabel = \"T\"\nicon = \"t\"\naction = { type = \"hide-deck\" }\n";
    let other = twin.replace("eins", "zwei");
    let text = format!("[[page]]\nname = \"P\"\n{twin}{other}");
    let page = "[[page]]\nname = \"P\"\n";
    check(
        &text,
        |config| {
            config.pages[0].keys.remove(0);
        },
        &format!("{page}{twin}"),
    );
    check(
        &text,
        |config| config.pages[0].keys[0].label = "U".into(),
        &text.replacen("\"T\"", "\"U\"", 1),
    );
    check(
        &text,
        |config| config.pages[0].keys[1].label = "U".into(),
        &format!("{page}{twin}{}", other.replace("\"T\"", "\"U\"")),
    );
}

/// Two of label, icon and action are the same everywhere, but only one key is
/// the same in all three.
#[test]
fn the_most_similar_key_is_continued() {
    let entry = |label: &str, icon: &str| {
        format!(
            "\n# {label} {icon}\n[[page.key]]\nlabel = \"{label}\"\nicon = \"{icon}\"\naction = {{ type = \"hide-deck\" }}\n"
        )
    };
    let (one, two) = (entry("T", "eins"), entry("T", "zwei"));
    let held = format!("{two}hold = true\n");
    let pages = ["[[page]]\nname = \"P\"\n", "\n[[page]]\nname = \"Q\"\n"];
    // On the same page, and when it goes to another one at the same time.
    check(
        &format!("{}{one}{two}", pages[0]),
        |config| {
            config.pages[0].keys.remove(0);
            config.pages[0].keys[0].hold = true;
        },
        &format!("{}{held}", pages[0]),
    );
    check(
        &format!("{}{one}{two}{}", pages[0], pages[1]),
        |config| {
            let mut key = config.pages[0].keys.pop().unwrap();
            config.pages[0].keys.clear();
            key.hold = true;
            config.pages[1].keys.push(key);
        },
        &format!("{}{}{held}", pages[0], pages[1]),
    );
}

/// The second page with everything in it, and the first without the header.
const SECOND: &str = "\n# Zweite Seite\n[[page]]\nname = \"Zwei\"\n";

#[test]
fn pages_can_be_changed_as_a_whole() {
    check(
        PAGES,
        |config| config.pages[0].name = "Apps".into(),
        &PAGES.replace("\"Eins\" # die", "\"Apps\" # die"),
    );
    let page = "\n[[page]]\nname = \"Neu\"\n";
    let new = |keys: Vec<Key>| Page {
        name: "Neu".into(),
        keys,
    };
    check(
        PAGES,
        |config| config.pages.push(new(vec![key("N")])),
        &before(PAGES, "\n# [discord]", &format!("{page}{NEW}")),
    );
    check(
        PAGES,
        |config| config.pages.insert(1, new(Vec::new())),
        &before(PAGES, SECOND, page),
    );
    check(
        PAGES,
        |config| config.pages.insert(0, new(Vec::new())),
        &before(PAGES, "\n# Seite für", page),
    );
    // The header of the file stays at the top.
    let header = "# Meine Tasten\n# Stand: Dezember\n";
    let (_, first) = PAGES.split_once(header).unwrap();
    let (first, _) = first.split_once(SECOND).unwrap();
    let rest = "\n# [discord]\n# client_id = \"1\"\n";
    check(
        PAGES,
        |config| config.pages.swap(0, 1),
        &format!("{header}{SECOND}{D}{first}{rest}"),
    );
    check(
        PAGES,
        |config| {
            config.pages.remove(1);
        },
        &format!("{header}{first}{rest}"),
    );
    let headings = "\n# === Internet ===\n\n# === Spiele ===\n";
    check(
        PAGES,
        |config| {
            config.pages.remove(0);
        },
        &format!("{header}{headings}{SECOND}{D}{rest}"),
    );
}

#[test]
fn a_page_can_be_new_with_the_keys_of_a_deleted_one() {
    let new = changed(PAGES, |config| {
        let keys = config.pages.remove(0).keys;
        let page = Page {
            name: "Neu".into(),
            keys,
        };
        config.pages.push(page);
    });
    for part in [A, B, C, D, "# Meine Tasten", "=== Internet", "=== Spiele"] {
        assert_eq!(new.matches(part).count(), 1, "{part}\n{new}");
    }
}

#[test]
fn a_header_without_a_blank_line_stays_as_well() {
    let page = |name: &str| format!("[[page]]\nname = \"{name}\"\n");
    let text = format!("# LedgeDeck\n{}{}", page("a"), page("b"));
    check(
        &text,
        |config| {
            config.pages.remove(0);
        },
        &format!("# LedgeDeck\n{}", page("b")),
    );
}

/// Sections may stand anywhere, and none may end up in the wrong place.
#[test]
fn sections_between_the_pages_are_kept() {
    let page = |name: &str| format!("\n# Seite {name}\n[[page]]\nname = \"{name}\"\n");
    let discord = "\n# Discord\n[discord]\nclient_id = \"1\" # App\n";
    let home = "\n# Haus\n\n[home]\nlights = [ 'light.a' ]\n";
    let pages = [page("a"), page("b"), page("c")];
    let text = format!(
        "# Kopf\n{}{discord}{}{home}{}",
        pages[0], pages[1], pages[2]
    );
    let new = changed(&text, |config| config.pages.rotate_left(1));
    for part in pages.iter().map(String::as_str).chain([discord, home]) {
        assert_eq!(new.matches(part).count(), 1, "{part}\n{new}");
    }
    let new = changed(&text, |config| {
        config.pages.truncate(1);
    });
    assert!(new.contains(discord) && new.contains(home), "{new}");
}

#[test]
fn unusual_files_can_be_edited() {
    // A key with a section in between, which TOML allows.
    let key = "\n[[page.key]]\nlabel = \"K\"\nicon = \"k\"\naction = { type = \"hide-deck\" }\n";
    let texts = [
        // Everything in one place.
        "page = [{ name = \"P\", key = [{ label = \"K\", icon = \"k\", action = { type = \"run\", command = [\"x\"] } }] }, { name = \"Q\" }] # Seiten\ndiscord = { client_id = \"1\" }\nhome = { url = \"http://ha\", lights = [\"light.a\", \"light.b\"], names = { \"light.a\" = \"A\" } } # Haus\n".to_owned(),
        // The same over several lines and with comments.
        "# Kopf\npage = [\n  # erste\n  { name = \"P\", key = [\n    # Taste\n    { label = \"K\", icon = \"k\", action = { type = \"run\", command = [\"x\"] } }, # Ende\n    { label = \"L\", icon = \"l\", action = { type = \"hide-deck\" } },\n  ] },\n  # zweite\n  { name = \"Q\", key = [] }\n]\n# Haus\nhome.url = \"http://ha\"\nhome.lights = [\"light.a\", \"light.b\"] # Lampen\nhome.names.\"light.a\" = \"A\"\ndiscord.client_id = \"1\"\n".to_owned(),
        // Keys in the page, sections between and no line end.
        format!("[[page]]\nname = \"P\"\nkey = [\n  {{ label = \"K\", icon = \"k\", action = {{ type = \"run\", command = [\"x\"] }} }}, # Taste\n]\n[home]\nurl = \"http://ha\"\nentities = [\"light.b\", \"light.a\"]\nnames = {{ \"light.a\" = \"A\" }}\n[[page]]\nname = \"Q\"\n{key}\n[discord]\nclient_id = \"1\""),
        // A section in the middle of a page and names before their section.
        format!("[[page]]\nname = \"P\"\n{key}\n[home.names]\n\"light.a\" = \"A\"\n{}\n[home]\nurl = \"http://ha\"\nlights = [\"light.a\", \"light.b\"]\n\n[[page]]\nname = \"Q\"\n\n[discord]\nclient_id = \"1\"\n", key.replace('K', "L")),
        // Inline tables over several lines, as TOML 1.1 has them.
        format!("# Kopf\n\ndiscord.client_id = \"1\"\nhome.url = \"http://ha\"\nhome.entities = [ \"light.b\", \"light.a\" ]\n\n[[page]]\nname = \"P\"\n[[page.key]]\nlabel = \"K\"\nicon = \"k\"\naction = {{\n  type = \"run\", # Art\n  command = [\"x\"], # Befehl\n}}\n{key}\n[[page]]\nname = \"Q\"\n\n[home.names]\n\"light.a\" = \"A\"\n"),
    ];
    type Change = fn(&mut Config);
    let changes: [(&str, Change); 20] = [
        ("label", |c| c.pages[0].keys[0].label = "Neu".into()),
        ("hold", |c| c.pages[0].keys[0].hold = true),
        ("settings", |c| c.pages[0].keys[0].action = Action::Settings),
        ("workspace", |c| {
            c.pages[0].keys[0].action = Action::Workspace { name: "1".into() }
        }),
        ("insert", |c| c.pages[0].keys.insert(0, key_n())),
        ("append", |c| c.pages[0].keys.push(key_n())),
        ("on an empty page", |c| c.pages[1].keys.push(key_n())),
        ("delete", |c| drop(c.pages[0].keys.remove(0))),
        ("to another page", |c| {
            let key = c.pages[0].keys.remove(0);
            c.pages[1].keys.push(key);
        }),
        ("rename", |c| c.pages[1].name = "Neu".into()),
        ("new page", |c| {
            c.pages.push(Page {
                name: "N".into(),
                keys: vec![key_n(), key_n()],
            })
        }),
        ("swap pages", |c| c.pages.swap(0, 1)),
        ("delete a page", |c| drop(c.pages.remove(0))),
        ("discord", |c| c.discord_client_id = Some("2".into())),
        ("no discord", |c| c.discord_client_id = None),
        ("url", |c| home(c).url = Some("http://neu".into())),
        ("no url", |c| home(c).url = None),
        ("entities", |c| {
            home(c).entities.insert(1, "sensor.n".into())
        }),
        ("names", |c| {
            home(c).names = [("light.b".to_owned(), "B".to_owned())].into();
        }),
        ("no home", |c| c.home = None),
    ];
    for text in &texts {
        for ending in ["\n", "\r\n"] {
            let text = text.replace('\n', ending);
            for (name, change) in changes {
                let new = changed(&text, change);
                assert_eq!(
                    new.matches("\r\n").count(),
                    if ending == "\n" {
                        0
                    } else {
                        new.matches('\n').count()
                    },
                    "{name}\n{new}"
                );
                assert_eq!(new.ends_with('\n'), text.ends_with('\n'), "{name}\n{new}");
                for comment in ["# Kopf", "# Haus", "# zweite"] {
                    let same = new.contains(comment) == text.contains(comment);
                    // Right above what has been deleted.
                    let gone = match comment {
                        "# Haus" => ["no home", "no url"].contains(&name),
                        _ => name == "delete a page",
                    };
                    assert!(same || gone, "{name} {comment}\n{new}");
                }
            }
        }
    }
}

fn key_n() -> Key {
    key("N")
}

#[test]
fn a_file_with_a_byte_order_mark_keeps_it() {
    let text = format!("\u{feff}{PAGES}");
    let new = changed(&text, |config| {
        config.pages[0].keys.remove(1);
    });
    assert_eq!(new, format!("\u{feff}{}", without(PAGES, B)));
}

#[test]
fn any_text_survives() {
    let texts = [
        "",
        "\"",
        "'",
        "\"\"\"'''",
        "\\",
        "a\nb",
        "a\r\nb",
        "\t",
        "\u{0}\u{7f}\u{85}",
        "ä 🎮",
        "# x",
        "$HOME",
    ];
    for text in texts {
        for ending in ["\n", "\r\n"] {
            changed(&PAGES.replace('\n', ending), |config| {
                config.pages[0].name = text.into();
                config.pages[0].keys[0].label = text.into();
                config.pages[1].keys[0].icon = text.into();
                config.pages[0].keys[1].action = Action::Launch {
                    command: words(&["x", text, text]),
                };
                let mut new = key(text);
                new.action = Action::Run {
                    command: words(&["x", text]),
                };
                config.pages[1].keys.push(new);
            });
        }
    }
}

#[test]
fn discord_and_home_come_and_go() {
    let end = "\n# [discord]";
    let new = changed(PAGES, |config| {
        config.discord_client_id = Some("42".into());
        config.home = Some(Home {
            url: Some("http://ha".into()),
            entities: words(&["sensor.b", "light.a"]),
            names: [("light.a".to_owned(), "Decke".to_owned())].into(),
        });
    });
    let sections = "\n[discord]\nclient_id = \"42\"\n\n[home]\nurl = \"http://ha\"\nentities = [\n  \"sensor.b\",\n  \"light.a\",\n]\n\n[home.names]\n\"light.a\" = \"Decke\"\n";
    assert!(new == before(PAGES, end, sections), "{new}");
    check(
        &new,
        |config| {
            config.discord_client_id = None;
            config.home = None;
        },
        PAGES,
    );
    let new = changed(PAGES, |config| config.home = Some(Home::default()));
    assert!(new == before(PAGES, end, "\n[home]\n"), "{new}");
}

#[test]
fn separate_lists_stay_until_the_devices_change() {
    let config = parse(LISTS).unwrap();
    let ids = [
        "climate.example_heating",
        "light.example_ceiling",
        "light.example_shelf",
        "light.example_counter",
        "sensor.example_temperature",
        "sensor.example_humidity",
        "sensor.example_power",
    ];
    assert_eq!(config.home.unwrap().entities, ids);
    check(
        LISTS,
        |config| home(config).url = Some("http://192.0.2.11:8123".into()),
        &LISTS.replace("192.0.2.10", "192.0.2.11"),
    );
    check(
        LISTS,
        |config| {
            let names = &mut home(config).names;
            names.insert("sensor.example_humidity".into(), "Air".into());
            names.remove("light.example_ceiling");
            names.insert("light.example_counter".into(), "Counter".into());
        },
        &LISTS
            .replace("\"Humidity\"  ", "\"Air\"  ")
            .replace("\"light.example_ceiling\" = \"Ceiling\"\n", "")
            .replace(
                "Not chosen\"\n",
                "Not chosen\"\n\"light.example_counter\" = \"Counter\"\n",
            ),
    );
}

#[test]
fn a_change_of_the_devices_makes_one_list_of_them() {
    let (top, rest) = LISTS
        .split_once("# The most important one first\n")
        .unwrap();
    let (_, bottom) = rest.split_once("  \"sensor.example_power\",\n]\n").unwrap();
    let around = |list: &str| format!("{top}{list}{bottom}");
    check(
        LISTS,
        |config| {
            let entities = &mut home(config).entities;
            let sensor = entities.pop().unwrap();
            entities.insert(0, sensor);
        },
        &around(
            "# The most important one first
entities = [
  \"sensor.example_power\",
  \"climate.example_heating\",
  \"light.example_ceiling\",
  \"light.example_shelf\", # behind the books
  # Second room
  \"light.example_counter\",
  # Only three, or it gets crowded
  \"sensor.example_temperature\",
  \"sensor.example_humidity\",
]
",
        ),
    );
    // The name goes as well, but not one that has had no device before.
    let new = changed(LISTS, |config| {
        let home = home(config);
        home.entities.retain(|id| id != "sensor.example_power");
        home.names.remove("sensor.example_power");
    });
    assert!(!new.contains("sensor.example_power"), "{new}");
    assert!(new.contains("\"light.example_unlisted\" = \"Not chosen\"\n"));
}

/// The comment behind the bracket is about the list and not about its first
/// device.
#[test]
fn what_is_said_about_a_separate_list_survives_its_first_device() {
    let home = "[[page]]\nname = \"P\"\n\n[home]\n";
    let text = format!(
        "{home}climate = [ # Klima\n  \"climate.a\",\n  \"climate.b\",\n]\nlights = [ # Lampen\n  \"light.a\",\n  \"light.b\",\n]\n"
    );
    check(
        &text,
        |config| {
            let entities = &mut config.home.as_mut().unwrap().entities;
            entities.retain(|id| id.ends_with(".b"));
        },
        &format!(
            "{home}entities = [\n  # Klima\n  \"climate.b\",\n  # Lampen\n  \"light.b\",\n]\n"
        ),
    );
}

#[test]
fn the_list_of_entities_is_edited_in_place() {
    let text = "[[page]]\nname = \"P\"\n\n[home] # Haus\nentities = [ # von oben\n    \"light.a\", # Decke\n    # Bad\n    \"sensor.b\",\n\n    # Unten\n\n    \"climate.c\"\n    # \"light.d\",\n] # Ende\n";
    let entities =
        |ids: &'static [&str]| move |config: &mut Config| home(config).entities = words(ids);
    check(
        text,
        entities(&["sensor.b", "light.a", "climate.c"]),
        &text.replace(
            "    \"light.a\", # Decke\n    # Bad\n    \"sensor.b\",\n",
            "    # Bad\n    \"sensor.b\",\n    \"light.a\", # Decke\n",
        ),
    );
    check(
        text,
        entities(&["light.a", "climate.c"]),
        &text.replace("    # Bad\n    \"sensor.b\",\n", ""),
    );
    check(
        text,
        entities(&["light.a", "sensor.b", "light.n"]),
        &text.replace(
            "\n    # Unten\n\n    \"climate.c\"\n",
            "    \"light.n\"\n\n    # Unten\n",
        ),
    );
    let short = "[[page]]\nname = \"P\"\n[home]\nentities = [\"light.a\", 'sensor.b']\n";
    check(
        short,
        entities(&["sensor.b", "light.n", "light.a"]),
        &short.replace(
            "[\"light.a\", 'sensor.b']",
            "['sensor.b', \"light.n\", \"light.a\"]",
        ),
    );
    check(
        short,
        entities(&[]),
        &short.replace("\"light.a\", 'sensor.b'", ""),
    );
}

#[test]
fn a_name_that_has_waited_comes_with_its_device() {
    const NAME: &str = "\"light.example_unlisted\" = \"Not chosen\"\n";
    let new = changed(LISTS, |config| {
        home(config).entities.push("light.example_unlisted".into());
    });
    assert!(new.contains(NAME), "{new}");
    assert_eq!(
        home(&mut parse(&new).unwrap()).names["light.example_unlisted"],
        "Not chosen"
    );
    // It waits again when the device goes without it.
    let new = changed(&new, |config| drop(home(config).entities.pop()));
    assert!(new.contains(NAME), "{new}");
    let new = changed(LISTS, |config| {
        let home = home(config);
        home.entities.push("light.example_unlisted".into());
        home.names
            .insert("light.example_unlisted".into(), "Chosen".into());
    });
    assert!(
        new.contains("\"light.example_unlisted\" = \"Chosen\"\n"),
        "{new}"
    );
    // One that is not valid would make the whole file invalid.
    let new = changed(&LISTS.replace("\"Not chosen\"", "\"\""), |config| {
        home(config).entities.push("light.example_unlisted".into());
    });
    assert!(!new.contains("\"light.example_unlisted\" = "), "{new}");
}

#[test]
fn a_file_that_has_changed_meanwhile_is_left_alone() {
    let before = parse(PAGES).unwrap();
    let mut after = before.clone();
    after.pages[0].name = "Neu".into();
    for other in [&PAGES.replace("Zwei", "Drei"), "[[page]\n", ""] {
        let file = File::new(other);
        let error = apply(&file.path, &before, &after, Backup::First).unwrap_err();
        assert!(matches!(error, ApplyError::Changed), "{error}");
        assert_eq!(file.text(), other);
        assert_eq!(file.names(), ["config.toml"]);
    }
    // Comments alone are no other configuration, and they are kept.
    let other = PAGES.replace("Stand: Dezember", "Stand: Januar");
    let file = File::new(&other);
    apply(&file.path, &before, &after, Backup::None).unwrap();
    assert_eq!(file.text(), other.replace("\"Eins\"", "\"Neu\""));
}

#[test]
fn an_impossible_configuration_is_not_written() {
    let _german = speak(Language::De);
    type Change = fn(&mut Config);
    let changes: [(Change, &str); 6] = [
        (|c| c.pages[0].keys = vec![key("N"); 19], "höchstens 18"),
        (|c| c.pages.clear(), "keine Seite"),
        (
            |c| {
                c.pages[0].keys[0].action = Action::Run {
                    command: Vec::new(),
                }
            },
            "leer",
        ),
        (|c| home(c).entities.push("switch.a".into()), "switch.a"),
        (|c| home(c).url = Some("http://me:pw@ha".into()), "Benutzer"),
        // It would be ignored.
        (
            |c| drop(home(c).names.insert("light.z".into(), String::new())),
            "Home Assistant",
        ),
    ];
    for (change, needle) in changes {
        let file = File::new(LISTS);
        let before = parse(LISTS).unwrap();
        let mut after = before.clone();
        change(&mut after);
        let error = apply(&file.path, &before, &after, Backup::First).unwrap_err();
        let ApplyError::Invalid(error) = error else {
            panic!("{error}");
        };
        assert!(error.reason.contains(needle), "{}", error.reason);
        assert_eq!(error.line, None, "the line would be one of another text");
        assert_eq!(file.text(), LISTS);
        assert_eq!(file.names(), ["config.toml"]);
    }
}

#[test]
fn a_file_that_is_gone_can_be_created_again() {
    let file = File::new(LISTS);
    let config = parse(LISTS).unwrap();
    // Not over one that is there again.
    let error = create(&file.path, &config, Some(DEFAULT)).unwrap_err();
    assert!(matches!(error, ApplyError::Changed), "{error}");
    assert_eq!(file.text(), LISTS);
    fs::remove_file(&file.path).unwrap();
    assert_eq!(create(&file.path, &config, Some(LISTS)).unwrap(), LISTS);
    assert_eq!(file.text(), LISTS);
    // Like any other new file.
    let usual = file.directory.path().join("other");
    fs::write(&usual, "").unwrap();
    let mode = |path| fs::metadata(path).unwrap().permissions().mode();
    assert_eq!(mode(&file.path), mode(&usual));
    fs::remove_file(&usual).unwrap();

    // Without its text, and without its directory. The explanations are in the
    // language of the program.
    for language in [Language::En, Language::De] {
        let _language = speak(language);
        let path = file
            .directory
            .path()
            .join(format!("{language:?}/config.toml"));
        let text = create(&path, &config, None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert_eq!(parse(&text).unwrap(), config);
        let first = default_text(language).lines().next().unwrap();
        assert!(text.starts_with(first), "{text}");
    }
    assert_eq!(file.names(), ["De", "En", "config.toml"]);
}

#[test]
fn a_file_that_is_gone_is_created_where_its_link_leads() {
    let file = File::new(LISTS);
    let link = file.directory.path().join("link");
    symlink("config.toml", &link).unwrap();
    fs::remove_file(&file.path).unwrap();
    create(&link, &parse(LISTS).unwrap(), Some(LISTS)).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(file.text(), LISTS);
}

#[test]
fn a_missing_file_is_an_error() {
    let file = File::new("");
    fs::remove_file(&file.path).unwrap();
    let config = parse(PAGES).unwrap();
    let error = apply(&file.path, &config, &config, Backup::First).unwrap_err();
    assert!(matches!(error, ApplyError::Io(_)), "{error}");
}

#[test]
fn the_first_change_keeps_a_backup() {
    let file = File::new(PAGES);
    let backup = file.path.with_extension("toml.bak");
    fs::write(&backup, "alt").unwrap();
    fs::set_permissions(&file.path, fs::Permissions::from_mode(0o600)).unwrap();
    let mut config = parse(PAGES).unwrap();
    for (name, kind) in [("1", Backup::First), ("2", Backup::None)] {
        let mut after = config.clone();
        after.pages[0].name = name.into();
        config = apply(&file.path, &config, &after, kind).unwrap().config;
        assert_eq!(fs::read_to_string(&backup).unwrap(), PAGES, "{name}");
    }
    let mode = fs::metadata(&backup).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(file.names(), ["config.toml", "config.toml.bak"]);
}

#[test]
fn links_and_permissions_survive() {
    let file = File::new("");
    let target = file.directory.path().join("dotfiles/config.toml");
    fs::create_dir(target.parent().unwrap()).unwrap();
    fs::write(&target, PAGES).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    fs::remove_file(&file.path).unwrap();
    symlink("dotfiles/config.toml", &file.path).unwrap();

    let before = parse(PAGES).unwrap();
    let mut after = before.clone();
    after.pages.pop();
    apply(&file.path, &before, &after, Backup::First).unwrap();
    assert!(fs::symlink_metadata(&file.path).unwrap().is_symlink());
    let mode = fs::metadata(&target).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    assert_eq!(parse(&file.text()).unwrap(), after);
    // Next to the real file.
    let backup = target.with_extension("toml.bak");
    assert_eq!(fs::read_to_string(backup).unwrap(), PAGES);
    assert_eq!(file.names(), ["config.toml", "dotfiles"]);
}

#[test]
fn undoing_brings_back_the_exact_text() {
    let file = File::new(PAGES);
    let before = parse(PAGES).unwrap();
    let mut after = before.clone();
    after.pages[0].keys.remove(0);
    let applied = apply(&file.path, &before, &after, Backup::None).unwrap();
    assert!(!file.text().contains("# der Browser"));

    let config = restore(&file.path, &applied.after, &applied.before, Backup::First).unwrap();
    assert_eq!((config, file.text().as_str()), (before, PAGES));
    let backup = file.path.with_extension("toml.bak");
    assert_eq!(fs::read_to_string(backup).unwrap(), applied.after);
    // And forth again.
    let config = restore(&file.path, &applied.before, &applied.after, Backup::None).unwrap();
    assert_eq!((config, file.text()), (after, applied.after));
}

#[test]
fn only_the_expected_text_is_undone() {
    let other = PAGES.replace("Stand: Dezember", "Stand: Januar");
    let file = File::new(&other);
    // A different comment is enough here.
    let error = restore(&file.path, PAGES, DEFAULT, Backup::First).unwrap_err();
    assert!(matches!(error, ApplyError::Changed), "{error}");
    let error = restore(&file.path, &other, "[[page]\n", Backup::First).unwrap_err();
    assert!(matches!(error, ApplyError::Invalid(_)), "{error}");
    let error = restore(&file.path, PAGES, "[[page]\n", Backup::First).unwrap_err();
    assert!(matches!(error, ApplyError::Changed), "{error}");
    assert_eq!(file.text(), other);
    assert_eq!(file.names(), ["config.toml"]);

    fs::write(&file.path, b"\xff").unwrap();
    let error = restore(&file.path, PAGES, DEFAULT, Backup::First).unwrap_err();
    assert!(matches!(error, ApplyError::Changed), "{error}");
}

#[test]
fn undoing_nothing_writes_nothing() {
    let file = File::new(PAGES);
    let config = restore(&file.path, PAGES, PAGES, Backup::First).unwrap();
    assert_eq!(config, parse(PAGES).unwrap());
    assert_eq!(file.names(), ["config.toml"]);
}

/// A small xorshift generator.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Less than `end`.
    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn text(&mut self) -> String {
        let parts = [
            "a", "Ä", "\"", "'", " ", "\\", "#", "]", "=", "1", "\n", "🎮",
        ];
        (0..self.below(5)).map(|_| *self.pick(&parts)).collect()
    }

    fn command(&mut self) -> Vec<String> {
        let mut command = vec![(*self.pick(&["brave", "sh", "ü x"])).to_owned()];
        for _ in 0..self.below(4) {
            command.push(self.text());
        }
        command
    }

    fn action(&mut self) -> Action {
        match self.below(5) {
            0 => Action::Launch {
                command: self.command(),
            },
            1 => Action::Run {
                command: self.command(),
            },
            2 => Action::Workspace {
                name: format!("w{}", self.text()),
            },
            3 => Action::HideDeck,
            _ => Action::Settings,
        }
    }

    fn key(&mut self) -> Key {
        Key {
            label: self.text(),
            icon: self.text(),
            hold: self.below(3) == 0,
            action: self.action(),
        }
    }

    fn id(&mut self) -> String {
        let domain = *self.pick(&["light", "sensor", "climate"]);
        format!("{domain}.{}", self.below(6))
    }

    fn change(&mut self, config: &mut Config) {
        let page = self.below(config.pages.len());
        let other = self.below(config.pages.len());
        let count = config.pages[page].keys.len();
        match self.below(18) {
            0 | 1 if count < 18 => {
                let key = self.key();
                config.pages[page].keys.insert(self.below(count + 1), key);
            }
            2 if count > 0 => drop(config.pages[page].keys.remove(self.below(count))),
            3 | 4 if count > 0 => {
                let key = config.pages[page].keys.remove(self.below(count));
                let keys = &mut config.pages[other].keys;
                if keys.len() < 18 {
                    keys.insert(self.below(keys.len() + 1), key);
                }
            }
            5 if count > 0 => config.pages[page].keys[self.below(count)].label = self.text(),
            6 if count > 0 => config.pages[page].keys[self.below(count)].icon = self.text(),
            7 if count > 0 => config.pages[page].keys[self.below(count)].hold ^= true,
            8 if count > 0 => config.pages[page].keys[self.below(count)].action = self.action(),
            9 if count > 0 && count < 18 => {
                let twin = self.pick(&config.pages[page].keys).clone();
                config.pages[page].keys.push(twin);
            }
            10 if config.pages.len() < 6 => {
                let keys = (0..self.below(3)).map(|_| self.key()).collect();
                let name = self.text();
                let index = self.below(config.pages.len() + 1);
                config.pages.insert(index, Page { name, keys });
            }
            11 if config.pages.len() > 1 => drop(config.pages.remove(page)),
            12 => config.pages.swap(page, other),
            13 => config.pages[page].name = self.text(),
            14 => {
                let id = Some(self.text());
                config.discord_client_id = id.filter(|_| self.below(4) > 0);
            }
            15 if self.below(4) == 0 => config.home = None,
            15 => {
                let url = Some("http://ha".to_owned());
                config.home.get_or_insert_default().url = url.filter(|_| self.below(3) > 0);
            }
            _ => self.change_home(config.home.get_or_insert_default()),
        }
    }

    fn change_home(&mut self, home: &mut Home) {
        let count = home.entities.len();
        match self.below(4) {
            0 if count > 0 => {
                let id = home.entities.remove(self.below(count));
                home.names.remove(&id);
            }
            1 if count > 0 => {
                let id = home.entities.remove(self.below(count));
                home.entities.insert(self.below(count), id);
            }
            2 if count > 0 => {
                let id = self.pick(&home.entities).clone();
                if home.names.remove(&id).is_none() {
                    home.names.insert(id, format!("n{}x", self.text()));
                }
            }
            _ => {
                let id = self.id();
                if !home.entities.contains(&id) {
                    home.entities.insert(self.below(count + 1), id);
                }
            }
        }
    }
}

/// The text of every key in the order of the file. None of them has a blank line
/// in it.
fn key_texts(text: &str) -> Vec<String> {
    let mut texts: Vec<String> = Vec::new();
    let mut is_inside = false;
    for line in text.lines() {
        if line.starts_with("[[page.key]]") {
            texts.push(String::new());
            is_inside = true;
        } else if line.is_empty() || line.starts_with("[[page]]") {
            is_inside = false;
        }
        if is_inside && let Some(text) = texts.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    texts
}

fn keys(config: &Config) -> Vec<&Key> {
    config.pages.iter().flat_map(|page| &page.keys).collect()
}

/// Runs of changes, several of them at once now and then, as after "undo" or
/// when the user is fast.
#[test]
fn any_sequence_of_changes_arrives_in_the_file() {
    for (name, text, seeds) in [
        ("Startbelegung", DEFAULT, 500),
        ("getrennte Listen", LISTS, 100),
        ("Kommentare", PAGES, 100),
    ] {
        for seed in 1..=seeds {
            let ending = if seed % 5 == 0 { "\r\n" } else { "\n" };
            try_out(name, &text.replace('\n', ending), seed);
        }
    }
}

fn try_out(name: &str, text: &str, seed: u64) {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let file = File::new(text);
    let mut config = parse(text).unwrap();
    let is_heading = |line: &&str| line.starts_with("# ===") || line.starts_with("# [");
    let headings: Vec<&str> = text.lines().filter(is_heading).collect();
    for step in 0..5 {
        let mut after = config.clone();
        for _ in 0..=random.below(3) {
            random.change(&mut after);
        }
        let old = file.text();
        let context = || format!("{name}, seed {seed}, step {step}\n{old}\n{after:#?}");
        let applied = apply(&file.path, &config, &after, Backup::None);
        let applied = applied.unwrap_or_else(|error| panic!("{error} {}", context()));
        let new = file.text();
        assert!(applied.config == after, "{}", context());
        assert!(parse(&new).as_ref() == Ok(&after), "{}", context());

        // The header and the headings are still there, each of them once.
        assert_eq!(new.lines().next(), text.lines().next(), "{}", context());
        for heading in &headings {
            let count = new.lines().filter(|line| line == heading).count();
            assert_eq!(count, 1, "{heading} {}\n{new}", context());
        }
        // Whatever has not changed has kept its text.
        let new = new.replace("\r\n", "\n");
        let (olds, news) = (keys(&config), keys(&after));
        let texts = key_texts(&old);
        assert_eq!(texts.len(), olds.len(), "{}", context());
        for (key, text) in olds.iter().zip(texts) {
            let count = |keys: &[&Key]| keys.iter().filter(|other| *other == key).count();
            if count(&news) >= count(&olds) {
                assert!(new.contains(&text), "{text} {}\n{new}", context());
            }
        }
        config = after;
    }
}

#[test]
fn a_configuration_is_checked_like_a_file() {
    let _german = speak(Language::De);
    let config = |text: &str| parse(text).unwrap();
    for text in [DEFAULT, LISTS] {
        assert_eq!(validate(&config(text)), Ok(()));
    }
    assert!(
        home(&mut config(LISTS))
            .names
            .contains_key("light.example_unlisted")
    );
    let refused = |change: fn(&mut Config)| {
        let mut changed = config(LISTS);
        change(&mut changed);
        let error = validate(&changed).unwrap_err();
        assert_eq!(error.line, None);
        error.reason
    };
    assert!(refused(|config| config.pages.clear()).contains("keine Seite"));
    let too_many = refused(|config| {
        let key = config.pages[0].keys[0].clone();
        config.pages[0].keys = vec![key; 19];
    });
    assert!(too_many.contains("höchstens 18"), "{too_many}");
    let without_words = refused(|config| {
        config.pages[0].keys[0].action = Action::Run { command: vec![] };
    });
    assert_eq!(without_words, "Der Befehl ist leer.");
    let long_name = refused(|config| {
        let home = config.home.as_mut().unwrap();
        let id = home.entities[0].clone();
        home.names.insert(id, "x".repeat(41));
    });
    assert!(long_name.contains("höchstens 40"), "{long_name}");
}

#[test]
fn the_backup_changes_places_with_a_broken_file() {
    let file = File::new("[[page]\n");
    let backup = file.directory.path().join("config.toml.bak");
    assert!(!has_backup(&file.path));
    assert!(matches!(restore_backup(&file.path), Err(ApplyError::Io(_))));
    fs::write(&backup, "[[page]\n# auch kaputt").unwrap();
    assert!(!has_backup(&file.path));
    assert!(matches!(
        restore_backup(&file.path),
        Err(ApplyError::Invalid(_))
    ));
    assert_eq!(file.text(), "[[page]\n");

    // Whatever it was, even if it is no text at all.
    for broken in [&b"[[page]\n"[..], b"\xff\xfe"] {
        fs::write(&file.path, broken).unwrap();
        fs::write(&backup, DEFAULT).unwrap();
        assert!(has_backup(&file.path));
        assert_eq!(restore_backup(&file.path).unwrap(), parse(DEFAULT).unwrap());
        assert_eq!(file.text(), DEFAULT);
        assert_eq!(fs::read(&backup).unwrap(), broken);
        assert_eq!(file.names(), ["config.toml", "config.toml.bak"]);
    }
}

#[test]
fn the_backup_lies_next_to_the_real_file() {
    let real = File::new("[[page]\n");
    let links = tempfile::tempdir().unwrap();
    let link = links.path().join("config.toml");
    symlink(&real.path, &link).unwrap();
    fs::write(real.directory.path().join("config.toml.bak"), DEFAULT).unwrap();
    assert!(has_backup(&link));
    restore_backup(&link).unwrap();
    assert_eq!(real.text(), DEFAULT);
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
}

#[test]
fn a_file_that_is_valid_again_is_not_replaced_by_the_backup() {
    let mine = DEFAULT.replace("\"Apps\"", "\"Repariert\"");
    let file = File::new(&mine);
    let backup = file.directory.path().join("config.toml.bak");
    fs::write(&backup, DEFAULT).unwrap();
    let error = restore_backup(&file.path).unwrap_err();
    assert!(matches!(error, ApplyError::Changed), "{error}");
    assert_eq!(file.text(), mine);
    assert_eq!(fs::read_to_string(&backup).unwrap(), DEFAULT);
}
