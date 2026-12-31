//! `install.sh` in a home directory of its own, with stand-ins for everything
//! that it calls. The user's systemd never hears of it.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use gtk::gio::prelude::*;
use ledgedeck::i18n::{Language, choose};
use tempfile::TempDir;

/// The stand-ins note how they were called and fail if a file tells them to.
const CARGO: &str = r#"#!/bin/bash
echo "cargo $*" >> "$LOG"
[ ! -e "$FAIL/cargo" ] || exit 101
while [ "$1" != --target-dir ]; do shift; done
mkdir -p "$2/release"
echo "deck $(cat "$FAIL/../version")" > "$2/release/ledgedeck"
"#;
const SYSTEMCTL: &str = r#"#!/bin/bash
echo "systemctl $*" >> "$LOG"
[ ! -e "$FAIL/$2-$4" ]
"#;
const PKG_CONFIG: &str = r#"#!/bin/bash
echo "$*" >> "$FAIL/../libraries"
[ ! -e "$FAIL/${!#}" ]
"#;
const ICON_CACHE: &str = r#"#!/bin/bash
echo "icon cache of ${!#}" >> "$LOG"
[ ! -e "$FAIL/icon-cache" ]
"#;
const SLEEP: &str = "#!/bin/bash\n";
/// As old as a test wants it.
const RUSTC: &str = r#"#!/bin/bash
echo "rustc $(cat "$FAIL/../rust") (0123456 2026-01-01)"
"#;

struct Computer {
    directory: TempDir,
    home: &'static str,
    /// What it says is compared with the German texts, unless a test is about
    /// the language.
    locale: Vars,
}

type Vars = &'static [(&'static str, &'static str)];
const GERMAN: Vars = &[("LANG", "de_DE.UTF-8")];
const ENGLISH: Vars = &[("LANG", "en_US.UTF-8")];

struct Run {
    worked: bool,
    output: String,
    /// What has been called since the last run.
    calls: Vec<String>,
}

/// Whether there is a systemd to install for.
const CHECK: &str = "systemctl --user show --property=Version";

impl Computer {
    fn new() -> Self {
        Self::with_home("home")
    }

    fn with_home(home: &'static str) -> Self {
        let computer = Self {
            directory: tempfile::tempdir().unwrap(),
            home,
            locale: GERMAN,
        };
        let source = Path::new(env!("CARGO_MANIFEST_DIR"));
        for directory in ["repository/data/icons", "bin", "fail", computer.home] {
            fs::create_dir_all(computer.path(directory)).unwrap();
        }
        for file in [
            "install.sh",
            "Cargo.toml",
            "data/ledgedeck.service",
            "data/icons/ledgedeck.svg",
            "data/io.github.seezy74.LedgeDeck.Settings.desktop",
        ] {
            fs::copy(source.join(file), computer.path("repository").join(file)).unwrap();
        }
        for (name, script) in [
            ("cargo", CARGO),
            ("systemctl", SYSTEMCTL),
            ("pkg-config", PKG_CONFIG),
            ("sleep", SLEEP),
            ("rustc", RUSTC),
            ("gtk4-update-icon-cache", ICON_CACHE),
            // How it knows Arch Linux.
            ("pacman-key", SLEEP),
        ] {
            let path = computer.path("bin").join(name);
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        computer.write("version", "1");
        computer.write("rust", "1.101.0");
        computer
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.path(name)).ok()
    }

    fn run(&self, arguments: &[&str]) -> Run {
        self.run_with_path("", arguments)
    }

    fn run_with_path(&self, more: &str, arguments: &[&str]) -> Run {
        self.run_in(&format!("/usr/bin{more}"), arguments)
    }

    /// `path` comes after the stand-ins.
    fn run_in(&self, path: &str, arguments: &[&str]) -> Run {
        let log = self.path("log");
        fs::write(&log, "").unwrap();
        let output = Command::new("/bin/bash")
            .arg(self.path("repository/install.sh"))
            .args(arguments)
            .env_clear()
            .envs(self.locale.iter().copied())
            .env("PATH", format!("{}:{path}", self.path("bin").display()))
            .env("HOME", self.path(self.home))
            .env("XDG_CONFIG_HOME", self.path(self.home).join(".config"))
            .env("LOG", &log)
            .env("FAIL", self.path("fail"))
            .output()
            .unwrap();
        let text = [output.stdout, output.stderr].concat();
        Run {
            worked: output.status.success(),
            output: String::from_utf8(text).unwrap(),
            calls: self
                .read("log")
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect(),
        }
    }

    /// Only what the script needs itself, as everything else may be in /usr/bin.
    fn tools(&self) -> String {
        let tools = self.path("tools");
        fs::create_dir(&tools).unwrap();
        for tool in ["dirname", "rm", "mkdir", "mktemp", "chmod", "mv", "cat"] {
            symlink(Path::new("/usr/bin").join(tool), tools.join(tool)).unwrap();
        }
        tools.display().to_string()
    }

    fn installed(&self) -> (Option<String>, Option<String>) {
        (self.read(BINARY), self.read(UNIT))
    }

    /// Nothing half finished is left behind.
    fn assert_tidy(&self) {
        for (directory, name) in [
            ("home/.local/bin", "ledgedeck"),
            ("home/.config/systemd/user", "ledgedeck.service"),
            (
                ENTRY.rsplit_once('/').unwrap().0,
                "io.github.seezy74.LedgeDeck.Settings.desktop",
            ),
            (
                ICON.rsplit_once('/').unwrap().0,
                "io.github.seezy74.LedgeDeck.Settings.svg",
            ),
        ] {
            let Ok(entries) = fs::read_dir(self.path(directory)) else {
                continue;
            };
            let names: Vec<_> = entries.map(|entry| entry.unwrap().file_name()).collect();
            assert!(names.iter().all(|other| other == name), "{names:?}");
        }
    }
}

const BINARY: &str = "home/.local/bin/ledgedeck";
const UNIT: &str = "home/.config/systemd/user/ledgedeck.service";
const ENTRY: &str = "home/.local/share/applications/io.github.seezy74.LedgeDeck.Settings.desktop";
const ICON: &str = "home/.local/share/icons/hicolor/scalable/apps/\
                    io.github.seezy74.LedgeDeck.Settings.svg";
const CONFIG: &str = "home/.config/ledgedeck/config.toml";
const STATE: &str = "home/.local/state/ledgedeck/voice.json";

#[test]
fn installing_twice_is_an_update_and_leaves_the_users_files_alone() {
    let computer = Computer::new();
    computer.write(CONFIG, "mine");
    computer.write(STATE, "mine too");
    for version in ["1", "2"] {
        computer.write("version", version);
        let run = computer.run(&[]);
        assert!(run.worked, "{}", run.output);
        let (binary, unit) = computer.installed();
        assert_eq!(binary.unwrap(), format!("deck {version}\n"));
        // Word for word but for the description, which is in German here.
        let source = computer.read("repository/data/ledgedeck.service").unwrap();
        let (en, de) = ("the touch deck on", "das Touch-Deck auf dem");
        assert_eq!(unit.unwrap(), source.replace(&format!("{en} the"), de));
        assert_eq!(
            computer.read(ICON),
            computer.read("repository/data/icons/ledgedeck.svg")
        );
        assert!(
            computer
                .read(ENTRY)
                .unwrap()
                .contains("Icon=io.github.seezy74.LedgeDeck.Settings\n")
        );
        let mode = fs::metadata(computer.path(ENTRY)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o644);
        let mode = fs::metadata(computer.path(BINARY)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o755);
        assert_eq!(run.calls[0], CHECK);
        assert!(
            run.calls[1].starts_with("cargo build --release"),
            "{:?}",
            run.calls
        );
        let changes: Vec<_> = run.calls[2..]
            .iter()
            .filter(|call| !call.contains("is-active"))
            .collect();
        assert_eq!(
            changes,
            [
                "systemctl --user daemon-reload",
                "systemctl --user enable --quiet ledgedeck.service",
                "systemctl --user restart ledgedeck.service",
            ]
        );
        assert_eq!(computer.read(CONFIG).unwrap(), "mine");
        assert_eq!(computer.read(STATE).unwrap(), "mine too");
        computer.assert_tidy();
    }
}

/// The program that an entry starts, by the rules of the desktop.
fn started_by(entry: &Path) -> Vec<String> {
    let text = fs::read_to_string(entry).unwrap();
    let info = gio_unix::DesktopAppInfo::from_filename(entry).expect(&text);
    // Without the escapes of the file; what is left are the quotes.
    let words = gtk::glib::shell_parse_argv(info.commandline().unwrap()).unwrap();
    let word = |word: &std::ffi::OsString| word.to_str().unwrap().to_owned();
    words.iter().map(word).collect()
}

#[test]
fn the_settings_are_in_the_launcher_whatever_the_home_is_called() {
    for home in [
        "home",
        "Meine Dateien",
        "a\"b",
        "c$HOME`id`",
        "d\\e\\\\n",
        "f & @ 'g'",
        "h#;*?~",
        "100%f",
    ] {
        let computer = Computer::with_home(home);
        let run = computer.run(&[]);
        assert!(run.worked, "{home}: {}", run.output);
        let entry = computer.path(&ENTRY.replacen("home", home, 1));
        let program = computer.path(home).join(".local/bin/ledgedeck");
        assert!(program.exists(), "{home}");
        if home.contains('%') {
            // GLib looks for the program without undoing this, so it cannot start any
            // from there. The rules say it like this all the same.
            let text = fs::read_to_string(&entry).unwrap();
            assert!(
                text.contains("/100%%f/.local/bin/ledgedeck\" settings\n"),
                "{text}"
            );
        } else {
            let expected = [program.to_str().unwrap(), "settings"];
            assert_eq!(started_by(&entry), expected);
        }
        // Not everybody has this program.
        if let Ok(check) = Command::new("desktop-file-validate").arg(&entry).output() {
            let said = String::from_utf8_lossy(&check.stdout);
            assert!(check.status.success() && said.is_empty(), "{home}: {said}");
        }
    }
}

/// Everything in the launcher belongs to the window with this ID.
#[test]
fn the_entry_has_the_id_of_the_window() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    let id = "io.github.seezy74.LedgeDeck.Settings";
    let window = fs::read_to_string(source.join("src/settings/mod.rs")).unwrap();
    assert!(window.contains(&format!("const APP_ID: &str = \"{id}\";")));
    let entry = fs::read_to_string(source.join(format!("data/{id}.desktop"))).unwrap();
    assert!(
        entry.contains(&format!("\nStartupWMClass={id}\n")),
        "{entry}"
    );
}

/// The deck is what matters. It is running before anything else is tried.
#[test]
fn without_the_launcher_or_the_icon_the_deck_is_updated_all_the_same() {
    for (blocked, name) in [("applications", "App-Starter"), ("icons", "Symbol")] {
        let computer = Computer::new();
        // A file where a directory has to be.
        computer.write(&format!("home/.local/share/{blocked}"), "");
        let run = computer.run(&[]);
        assert!(run.worked, "{}", run.output);
        assert!(
            run.output.contains("Fertig. Das Deck läuft"),
            "{}",
            run.output
        );
        let is_hint = |line: &str| line.starts_with("Hinweis: ") && line.contains(name);
        assert!(run.output.lines().any(is_hint), "{}", run.output);
        assert!(!run.output.contains("Fehler"), "{}", run.output);
        assert_eq!(computer.read(ENTRY).is_some(), blocked != "applications");
        assert_eq!(computer.read(ICON).is_some(), blocked != "icons");
        // It must not send the user to something that is not there.
        let is_in_launcher = run.output.contains("im App-Starter unter");
        assert_eq!(is_in_launcher, blocked != "applications", "{}", run.output);
    }
    let computer = Computer::new();
    computer.write("home/.local/share/icons/hicolor/icon-theme.cache", "old");
    let calls = computer.run(&[]).calls;
    let place = |part: &str| calls.iter().position(|call| call.contains(part)).unwrap();
    assert!(place("restart") < place("icon cache"), "{calls:?}");
}

/// A cache that does not exist is not needed. Once there is one, everything that
/// others install without telling it would be invisible.
#[test]
fn an_icon_cache_is_refreshed_but_not_created() {
    let computer = Computer::new();
    let refreshed = |run: &Run| run.calls.iter().any(|call| call.contains("icon cache"));
    assert!(!refreshed(&computer.run(&[])));
    computer.write("home/.local/share/icons/hicolor/icon-theme.cache", "old");
    assert!(refreshed(&computer.run(&[])));
    // It is only an icon.
    computer.write("fail/icon-cache", "");
    let run = computer.run(&[]);
    assert!(
        run.worked && run.output.contains("Fertig"),
        "{}",
        run.output
    );
    assert!(refreshed(&computer.run(&["--entfernen"])));
    fs::remove_file(computer.path("bin/gtk4-update-icon-cache")).unwrap();
    let run = computer.run_in(&computer.tools(), &[]);
    assert!(run.worked && !refreshed(&run), "{}", run.output);
}

#[test]
fn a_missing_library_is_named_before_anything_happens() {
    for (library, version, package) in [
        ("gtk4-layer-shell-0", "1.3", "gtk4-layer-shell"),
        ("libadwaita-1", "1.9", "libadwaita"),
    ] {
        let computer = Computer::new();
        computer.write(&format!("fail/{library}"), "");
        let run = computer.run(&[]);
        assert!(!run.worked);
        let command = format!("sudo pacman -S {package}\n");
        assert!(run.output.contains(&command), "{}", run.output);
        assert!(run.output.contains(version), "{}", run.output);
        let asked = computer.read("libraries").unwrap();
        let question = format!("--atleast-version={version} {library}\n");
        assert!(asked.contains(&question), "{asked}");
        assert_eq!(run.calls, [""; 0]);
        assert_eq!(computer.installed(), (None, None));
    }
}

/// Cargo would only say so in the middle of its output, and without libpulse not
/// before minutes have passed.
#[test]
fn an_old_rust_and_a_missing_libpulse_are_noticed_before_the_build() {
    let manifest = include_str!("../Cargo.toml");
    let line = manifest
        .lines()
        .find_map(|line| line.strip_prefix("rust-version = \""));
    let needed = line.expect("rust-version").trim_end_matches('"');
    for (rust, is_new_enough) in [
        ("1.9.0", false),
        ("1.94.1", false),
        (&format!("{needed}.0"), true),
        ("1.96.0-nightly", true),
        ("1.101.0", true),
        ("2.0.0", true),
        // Whatever this is, cargo knows better.
        ("unknown", true),
    ] {
        for (locale, texts) in [
            (ENGLISH, ["or newer", "“rustup update”"]),
            (GERMAN, ["mindestens", "„rustup update“"]),
        ] {
            let mut computer = Computer::new();
            computer.locale = locale;
            computer.write("rust", rust);
            let run = computer.run(&[]);
            assert_eq!(run.worked, is_new_enough, "{rust}: {}", run.output);
            if !is_new_enough {
                assert_eq!(run.calls, [""; 0]);
                for text in texts.into_iter().chain([rust, needed]) {
                    assert!(run.output.contains(text), "{}", run.output);
                }
            }
        }
    }
    for (locale, help) in [
        (ENGLISH, "libpulse is missing."),
        (GERMAN, "libpulse fehlt."),
    ] {
        let mut computer = Computer::new();
        computer.locale = locale;
        computer.write("fail/libpulse", "");
        let run = computer.run(&[]);
        assert!(!run.worked && run.calls.is_empty(), "{}", run.output);
        assert!(run.output.contains(help), "{}", run.output);
        assert!(
            run.output.contains("sudo pacman -S libpulse\n"),
            "{}",
            run.output
        );
        fs::remove_file(computer.path("bin/pacman-key")).unwrap();
        let run = computer.run_in(&computer.tools(), &[]);
        assert!(run.output.contains(help), "{}", run.output);
        assert!(!run.output.contains("pacman"), "{}", run.output);
    }
}

#[test]
fn a_missing_pkg_config_is_not_taken_for_a_missing_library() {
    let computer = Computer::new();
    fs::remove_file(computer.path("bin/pkg-config")).unwrap();
    let run = computer.run_in(&computer.tools(), &[]);
    assert!(!run.worked);
    let command = "pkg-config fehlt. Installiere es mit: sudo pacman -S pkgconf";
    assert!(run.output.contains(command), "{}", run.output);
    assert!(!run.output.contains("gtk4-layer-shell"), "{}", run.output);
    assert_eq!(run.calls, [""; 0]);
}

/// Such as from a shell that has become the user with `su`.
#[test]
fn a_missing_systemd_is_noticed_before_the_build() {
    let computer = Computer::new();
    computer.write("fail/show-", "");
    let run = computer.run(&[]);
    assert!(!run.worked);
    let reason = "Dein systemd ist nicht erreichbar";
    assert!(run.output.contains(reason), "{}", run.output);
    assert_eq!(run.calls, [CHECK]);
    assert_eq!(computer.installed(), (None, None));
}

#[test]
fn every_refusal_of_systemd_is_explained() {
    for (file, reason) in [
        ("fail/daemon-reload-", "nicht neu eingelesen"),
        (
            "fail/enable-ledgedeck.service",
            "beim Anmelden nicht von selbst",
        ),
        ("fail/restart-", "läuft aber nicht"),
    ] {
        let computer = Computer::new();
        computer.write(file, "");
        let run = computer.run(&[]);
        assert!(!run.worked, "{file}");
        assert!(run.output.contains("Fehler: "), "{file}: {}", run.output);
        assert!(run.output.contains(reason), "{file}: {}", run.output);
        assert!(!run.output.contains("Fertig"), "{file}: {}", run.output);
    }
    // The second call finishes what the first one could not.
    let computer = Computer::new();
    computer.run(&[]);
    computer.write("fail/daemon-reload-", "");
    let run = computer.run(&["--entfernen"]);
    assert!(!run.worked);
    assert!(run.output.contains("--entfernen"), "{}", run.output);
    assert!(computer.run(&["--entfernen"]).worked);
    assert_eq!(computer.installed(), (None, None));
}

#[test]
fn a_failed_build_leaves_the_old_version_running() {
    let computer = Computer::new();
    computer.run(&[]);
    let before = computer.installed();
    computer.write("version", "2");
    computer.write("fail/cargo", "");
    let run = computer.run(&[]);
    assert!(!run.worked);
    assert_eq!(run.calls.len(), 2, "{:?}", run.calls);
    assert_eq!(computer.installed(), before);
    computer.assert_tidy();
}

#[test]
fn a_deck_that_does_not_come_up_is_an_error() {
    let computer = Computer::new();
    computer.write("fail/is-active-ledgedeck.service", "");
    let run = computer.run(&[]);
    assert!(!run.worked);
    let command = "journalctl --user -u ledgedeck";
    assert!(run.output.contains(command), "{}", run.output);
}

/// Such as from a text console. There is no display to start on.
#[test]
fn without_a_session_the_deck_waits_for_the_next_login() {
    let computer = Computer::new();
    computer.write("fail/is-active-graphical-session.target", "");
    let run = computer.run(&[]);
    assert!(run.worked, "{}", run.output);
    assert!(run.output.contains("nächsten Anmelden"), "{}", run.output);
    // Without uwsm it never does.
    let entry = "nur mit „Hyprland (uwsm-managed)“";
    assert!(run.output.contains(entry), "{}", run.output);
    let restarted = |call: &String| call.contains("restart");
    assert!(!run.calls.iter().any(restarted), "{:?}", run.calls);
}

#[test]
fn it_says_if_the_command_will_not_be_found() {
    let computer = Computer::new();
    let hint = "nicht in deinem PATH";
    let run = computer.run(&[]);
    assert!(run.output.contains(hint), "{}", run.output);
    let command = format!(
        "fish_add_path \"{}\"",
        computer.path("home/.local/bin").display()
    );
    assert!(run.output.contains(&command), "{}", run.output);
    let more = format!(":{}", computer.path("home/.local/bin").display());
    let run = computer.run_with_path(&more, &[]);
    assert!(run.worked && !run.output.contains(hint), "{}", run.output);
}

/// The hint is worth something only if the commands work as they are printed.
#[test]
fn what_it_says_about_the_path_works_in_every_shell() {
    for locale in [ENGLISH, GERMAN] {
        let mut computer = Computer::new();
        computer.locale = locale;
        let output = computer.run(&[]).output;
        let bin = computer.path("home/.local/bin");
        // Word for word as it was before there were others.
        if locale == GERMAN {
            let fish = format!(
                "\n{0} ist nicht in deinem PATH. Der Befehl „ledgedeck“ wird deshalb nicht\n\
                 gefunden. In der fish-Shell behebt das einmalig: fish_add_path \"{0}\"\n",
                bin.display()
            );
            assert!(output.contains(&fish), "{output}");
        }
        for shell in ["bash", "zsh"] {
            let start = format!("  {shell}:");
            let line = output.lines().find_map(|line| line.strip_prefix(&start));
            let command = line.expect(&output).trim();
            // Not everybody has both.
            let call = |arguments: &[&str]| {
                let mut call = Command::new(Path::new("/usr/bin").join(shell));
                call.args(arguments).env_clear().env("PATH", "/usr/bin");
                call.env("HOME", computer.path("home")).output()
            };
            let Ok(run) = call(&["-c", command]) else {
                continue;
            };
            assert!(run.status.success(), "{command}");
            let found = call(&["-ic", "command -v ledgedeck"]).unwrap().stdout;
            let found = String::from_utf8(found).unwrap();
            assert_eq!(Path::new(found.trim()), bin.join("ledgedeck"), "{command}");
        }
    }
}

#[test]
fn removing_keeps_configuration_and_logins_and_can_be_repeated() {
    let computer = Computer::new();
    computer.write(CONFIG, "mine");
    computer.write(STATE, "mine too");
    computer.run(&[]);
    let run = computer.run(&["--entfernen"]);
    assert!(run.worked, "{}", run.output);
    assert_eq!(
        run.calls,
        [
            "systemctl --user disable --now ledgedeck.service",
            "systemctl --user daemon-reload"
        ]
    );
    assert_eq!(computer.installed(), (None, None));
    assert_eq!((computer.read(ENTRY), computer.read(ICON)), (None, None));
    assert_eq!(computer.read(CONFIG).unwrap(), "mine");
    assert_eq!(computer.read(STATE).unwrap(), "mine too");
    let [config, state] = [".config/ledgedeck", ".local/state/ledgedeck"]
        .map(|directory| computer.path("home").join(directory));
    // Without the quotes a space would make it delete something else.
    let command = format!("rm -r \"{}\" \"{}\"\n", config.display(), state.display());
    for hint in [
        command.as_str(),
        "secret-tool clear application ledgedeck kind discord",
        "secret-tool clear application ledgedeck kind home-assistant",
    ] {
        assert!(run.output.contains(hint), "{}", run.output);
    }
    let again = computer.run(&["--entfernen"]);
    assert!(again.worked, "{}", again.output);
}

/// Otherwise the deck would run on without a unit that could stop it.
#[test]
fn a_deck_that_cannot_be_stopped_is_not_removed() {
    let computer = Computer::new();
    computer.run(&[]);
    let before = computer.installed();
    computer.write("fail/disable-ledgedeck.service", "");
    let run = computer.run(&["--entfernen"]);
    assert!(!run.worked);
    assert_eq!(computer.installed(), before);
}

#[test]
fn an_unknown_option_changes_nothing() {
    let computer = Computer::new();
    let run = computer.run(&["--entferne"]);
    assert!(!run.worked);
    assert!(run.output.contains("--entfernen"), "{}", run.output);
    assert_eq!(run.calls, [""; 0]);
}

/// The program and the script choose on their own, so they have to agree.
#[test]
fn it_speaks_the_language_of_the_program() {
    const DE: &str = "de_DE.UTF-8";
    const EN: &str = "en_US.UTF-8";
    const CASES: &[Vars] = &[
        &[],
        &[("LANG", "de_DE.UTF-8")],
        &[("LANG", "de_AT@euro")],
        &[("LANG", "DE")],
        &[("LANG", "de-CH")],
        &[("LANG", "den_CA")],
        &[("LANG", "fr_FR.UTF-8")],
        &[("LC_ALL", EN), ("LANG", DE)],
        &[("LC_ALL", ""), ("LC_MESSAGES", DE), ("LANG", EN)],
        &[("LANG", EN), ("LC_NUMERIC", DE)],
        &[("LANGUAGE", "de")],
        &[("LANGUAGE", "de"), ("LANG", "C.UTF-8")],
        &[("LANGUAGE", "de"), ("LANG", "POSIX")],
        &[("LANGUAGE", ":fr:de_AT:en"), ("LANG", EN)],
        &[("LANGUAGE", "fr:it"), ("LANG", DE)],
        &[("LANGUAGE", "en:de"), ("LANG", DE)],
        &[("LANGUAGE", ""), ("LANG", DE)],
        &[("LANGUAGE", "* ?:de"), ("LANG", EN)],
    ];
    let mut computer = Computer::new();
    let mut german = 0;
    for vars in CASES {
        computer.locale = vars;
        let run = computer.run(&["--help"]);
        assert!(run.worked, "{}", run.output);
        let var = |name: &str| vars.iter().find(|(other, _)| *other == name);
        let begins = match choose(|name| var(name).map(|(_, value)| value.to_string())) {
            Language::En => "Usage:\n",
            Language::De => "Aufruf:\n",
        };
        assert!(run.output.contains(begins), "{vars:?}: {}", run.output);
        german += usize::from(begins == "Aufruf:\n");
    }
    assert_eq!(german, 8);
}

#[test]
fn in_english_it_says_everything_in_english() {
    let install = |fail: &str| {
        let mut computer = Computer::new();
        computer.locale = ENGLISH;
        if !fail.is_empty() {
            computer.write(fail, "");
        }
        let run = computer.run(&[]);
        assert_no_german(&run.output);
        (computer, run)
    };
    let (computer, run) = install("");
    assert!(run.worked, "{}", run.output);
    for text in [
        "Building LedgeDeck.",
        "Done. The deck is running",
        "open “LedgeDeck Settings” in the launcher",
        "is not in your PATH",
    ] {
        assert!(run.output.contains(text), "{}", run.output);
    }
    let unit = computer.read("repository/data/ledgedeck.service");
    assert_eq!(computer.read(UNIT), unit);
    // The entry has both languages in it.
    let entry = computer.read(ENTRY).unwrap();
    for name in [
        "Name=LedgeDeck Settings\n",
        "Name[de]=LedgeDeck-Einstellungen\n",
    ] {
        assert!(entry.contains(name), "{entry}");
    }

    let run = computer.run(&["--remove"]);
    assert!(run.worked, "{}", run.output);
    assert_no_german(&run.output);
    assert!(run.output.contains("rm -r \""), "{}", run.output);
    assert!(run.output.contains("“Authorized Apps”"), "{}", run.output);
    assert_eq!(computer.installed(), (None, None));

    for (fail, text) in [
        ("fail/libadwaita-1", "libadwaita 1.9 is missing."),
        ("fail/show-", "Your systemd cannot be reached."),
        ("fail/cargo", "The build failed."),
        ("fail/daemon-reload-", "has not reloaded its services"),
        ("fail/enable-ledgedeck.service", "will not start by itself"),
        ("fail/restart-", "is installed but not running"),
    ] {
        let (_computer, run) = install(fail);
        assert!(!run.worked, "{fail}");
        assert!(run.output.contains(text), "{fail}: {}", run.output);
        assert!(run.output.contains("Error: "), "{fail}: {}", run.output);
    }
    for (fail, text) in [
        ("home/.local/share/applications", "Note: The entry in"),
        ("home/.local/share/icons", "Note: The icon for"),
        (
            "fail/is-active-graphical-session.target",
            "next time you log in, but only with “Hyprland (uwsm-managed)”",
        ),
    ] {
        let (_computer, run) = install(fail);
        assert!(run.worked && run.output.contains(text), "{}", run.output);
    }
}

fn assert_no_german(output: &str) {
    let has_sign = output.contains(['ä', 'ö', 'ü', 'Ä', 'Ö', 'Ü', 'ß', '„']);
    let words = ["Fehler", "Hinweis", "Fertig", "Das ", "Dienst", "fehlt"];
    let has_word = words.iter().any(|word| output.contains(word));
    assert!(!has_sign && !has_word, "{output}");
}

#[test]
fn the_options_have_a_name_in_both_languages() {
    for locale in [ENGLISH, GERMAN] {
        for remove in ["--remove", "--entfernen"] {
            let mut computer = Computer::new();
            computer.locale = locale;
            computer.run(&[]);
            let run = computer.run(&[remove]);
            assert!(run.worked, "{}", run.output);
            assert_eq!(computer.installed(), (None, None));
        }
        let mut computer = Computer::new();
        computer.locale = locale;
        let own = if locale == ENGLISH {
            "./install.sh --remove "
        } else {
            "./install.sh --entfernen "
        };
        for help in ["--help", "--hilfe", "-h"] {
            let run = computer.run(&[help]);
            assert!(run.worked && run.calls.is_empty(), "{}", run.output);
            assert!(run.output.contains(own), "{}", run.output);
        }
        for wrong in [&["--delete"][..], &["--remove", "now"]] {
            let run = computer.run(wrong);
            assert!(!run.worked && run.calls.is_empty(), "{}", run.output);
            assert!(run.output.contains(own), "{}", run.output);
        }
    }
}

/// Other distributions have other names for the packages.
#[test]
fn only_on_arch_linux_it_names_the_command() {
    for (locale, help) in [
        (ENGLISH, "with the package manager of your distribution"),
        (GERMAN, "mit der Paketverwaltung deiner Distribution"),
    ] {
        for (missing, name) in [
            ("bin/cargo", "cargo"),
            ("bin/pkg-config", "pkg-config"),
            ("gtk4-layer-shell-0", "gtk4-layer-shell 1.3"),
            ("libadwaita-1", "libadwaita 1.9"),
        ] {
            let mut computer = Computer::new();
            computer.locale = locale;
            fs::remove_file(computer.path("bin/pacman-key")).unwrap();
            if missing.starts_with("bin/") {
                fs::remove_file(computer.path(missing)).unwrap();
            } else {
                computer.write(&format!("fail/{missing}"), "");
            }
            let run = computer.run_in(&computer.tools(), &[]);
            assert!(!run.worked && run.calls.is_empty(), "{}", run.output);
            let line = format!(": {name} ");
            assert!(run.output.contains(&line), "{}", run.output);
            assert!(run.output.contains(help), "{}", run.output);
            assert!(!run.output.contains("pacman"), "{}", run.output);
        }
    }
}

/// All of them stand in one table, so that none is forgotten.
#[test]
fn the_script_has_every_text_in_both_languages() {
    let script = include_str!("../install.sh");
    let (before, rest) = script.split_once("declare -rA texts=(\n").unwrap();
    let (table, after) = rest.split_once("\n)\n").unwrap();
    let mut texts = std::collections::BTreeMap::new();
    for entry in table
        .split("\n    [")
        .map(|entry| entry.trim_start_matches([' ', '[']))
    {
        let (name, text) = entry.split_once("]='").unwrap();
        // What follows the closing quote is a comment on the next one.
        let (text, _) = text.rsplit_once('\'').unwrap();
        assert!(texts.insert(name, text).is_none(), "{name}");
    }
    assert!(texts.len() > 40, "{}", texts.len());
    for (name, text) in &texts {
        let (name, language) = name.rsplit_once('.').unwrap();
        let other = if language == "en" { "de" } else { "en" };
        let other = texts[format!("{name}.{other}").as_str()];
        assert_eq!(text.matches('%').count(), other.matches('%').count());
        assert_eq!(text.matches("%s").count(), other.matches("%s").count());
        assert_ne!(*text, other, "{name}");
        if language == "en" {
            assert_no_german(text);
        }
        let is_used = [" ", "\n", ")"].iter().any(|end| {
            let call = |command: &str| after.contains(&format!("{command} {name}{end}"));
            call("say") || call("fail") || name.starts_with("missing-")
        });
        assert!(is_used, "{name}");
    }
    for code in [before, after] {
        for line in code.lines().filter(|line| !line.trim().starts_with('#')) {
            assert!(
                !line.contains("echo '") && !line.contains(['“', '„']),
                "{line}"
            );
        }
    }
}

#[test]
fn the_entry_has_every_text_in_both_languages() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    let name = "data/io.github.seezy74.LedgeDeck.Settings.desktop";
    let entry = fs::read_to_string(source.join(name)).unwrap();
    for field in ["Name", "GenericName", "Comment", "Keywords"] {
        let value = |field: &str| {
            let start = format!("{field}=");
            let mut values = entry.lines().filter_map(|line| line.strip_prefix(&start));
            values.next().expect(field).to_owned()
        };
        let (en, de) = (value(field), value(&format!("{field}[de]")));
        assert_ne!(en, de);
        assert_no_german(&en);
    }
}
