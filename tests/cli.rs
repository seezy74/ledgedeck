use std::os::unix::net::UnixListener;
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const GERMAN: &str = "de_DE.UTF-8";
const ENGLISH: &str = "en_US.UTF-8";

/// On its own session bus, so that a deck in use is neither found nor toggled.
#[test]
fn toggle_without_a_running_deck_says_so() {
    for (language, reason) in [
        (GERMAN, "Fehler: LedgeDeck läuft nicht."),
        (ENGLISH, "Error: LedgeDeck is not running."),
    ] {
        let output = Command::new("dbus-run-session")
            .args(["--", env!("CARGO_BIN_EXE_ledgedeck"), "toggle"])
            .env_remove("LANGUAGE")
            .env("LC_ALL", language)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(reason), "{stderr}");
    }
}

/// Status, normal output and errors.
fn call(arguments: &[&str], variables: &[(&str, &str)]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_ledgedeck"))
        .args(arguments)
        .env_clear()
        .envs(variables.iter().copied())
        .output()
        .unwrap();
    let [out, error] = [output.stdout, output.stderr].map(|text| String::from_utf8(text).unwrap());
    (output.status.code().unwrap(), out, error)
}

#[test]
fn the_help_is_in_one_language_only() {
    let german = "\
Touch-Deck für den Xeneon Edge. Ohne Befehl startet das Deck

Aufruf: ledgedeck [BEFEHL]

Befehle:
  toggle    Blendet das laufende Deck aus oder wieder ein
  settings  Öffnet das Fenster mit den Einstellungen
  setup     Richtet die Anmeldung bei einem Dienst ein
  ha        Zeigt, was es in Home Assistant gibt
  help      Zeigt diese Hilfe oder die zu einem Befehl

Optionen:
  -h, --help     Zeigt diese Hilfe
  -V, --version  Zeigt die Version
";
    let english = "\
Touch deck for the Xeneon Edge. Starts the deck if no command is given

Usage: ledgedeck [COMMAND]

Commands:
  toggle    Hide the running deck, or show it again
  settings  Open the settings window
  setup     Set up the login for a service
  ha        Show what is available in Home Assistant
  help      Show this help or the help for a command

Options:
  -h, --help     Show this help
  -V, --version  Show the version
";
    for arguments in ["--help", "-h", "help"] {
        for (variables, help) in [
            (&[("LANG", GERMAN)][..], german),
            (&[("LANG", ENGLISH)], english),
            (&[("LANG", ENGLISH), ("LANGUAGE", "de:en")], german),
            // Texts are English, whatever the numbers are.
            (&[("LANG", ENGLISH), ("LC_NUMERIC", GERMAN)], english),
            (&[("LANG", "C")], english),
            (&[], english),
        ] {
            let expected = (0, help.to_owned(), String::new());
            assert_eq!(call(&[arguments], variables), expected);
        }
    }
    // Below a command, and with the status for a mistake if it is incomplete.
    for (arguments, status) in [
        (&["setup", "--help"][..], 0),
        (&["help", "setup"], 0),
        (&["setup"], 2),
        (&["ha"], 2),
        (&["help", "help"], 0),
        (&["toggle", "-h"], 0),
    ] {
        for (language, own, other) in [
            (GERMAN, "Aufruf: ", ["Usage", "Show"]),
            (ENGLISH, "Usage: ", ["Aufruf", "Zeigt"]),
        ] {
            let (code, out, error) = call(arguments, &[("LANG", language)]);
            assert_eq!(code, status, "{arguments:?}");
            let help = out + &error;
            assert!(help.contains(own), "{help}");
            for word in other.iter().chain(&["Print", "COMMAND>..."]) {
                assert!(!help.contains(word), "{help}");
            }
        }
    }
}

#[test]
fn a_mistyped_command_is_explained_in_the_language_of_the_system() {
    for (arguments, german, english) in [
        (
            &["togle"][..],
            "Fehler: Den Befehl „togle“ gibt es nicht.\n\nMeinst du „toggle“?\n\n\
             Aufruf: ledgedeck [BEFEHL]\n\nMit „--help“ siehst du, was möglich ist.\n",
            "Error: There is no command “togle”.\n\nDid you mean “toggle”?\n\n\
             Usage: ledgedeck [COMMAND]\n\nUse “--help” to see what you can do.\n",
        ),
        (
            &["setup", "discord", "{x}"],
            "Fehler: Die Angabe „{x}“ gehört hier nicht hin.\n\n\
             Aufruf: ledgedeck setup discord\n\nMit „--help“ siehst du, was möglich ist.\n",
            "Error: “{x}” does not belong here.\n\n\
             Usage: ledgedeck setup discord\n\nUse “--help” to see what you can do.\n",
        ),
        (
            &["--version=3"],
            "Fehler: Nach „--version“ gehört nichts, auch nicht „3“.\n\n\
             Aufruf: ledgedeck --version\n\nMit „--help“ siehst du, was möglich ist.\n",
            "Error: “--version” does not take a value, but “3” was given.\n\n\
             Usage: ledgedeck --version\n\nUse “--help” to see what you can do.\n",
        ),
    ] {
        for (language, text) in [(GERMAN, german), (ENGLISH, english)] {
            let expected = (2, String::new(), text.to_owned());
            assert_eq!(call(arguments, &[("LANG", language)]), expected);
        }
    }
}

/// Starts the deck, or something else, without a display and with nothing of the
/// user's session. Returns whether it has tried to reach Discord as well.
fn start(arguments: &[&str], with_bus: bool) -> (Output, bool) {
    let directory = tempfile::tempdir().unwrap();
    let path = |name: &str| directory.path().join(name);
    // Without any services that the bus could start.
    let bus = format!(
        "<busconfig><listen>unix:path={}</listen><policy context=\"default\">\
         <allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/>\
         </policy></busconfig>",
        path("bus").display()
    );
    std::fs::write(path("bus.conf"), bus).unwrap();
    let bus = format!("--config-file={}", path("bus.conf").display());
    let launcher = if with_bus {
        vec!["dbus-run-session", bus.as_str(), "--"]
    } else {
        vec!["env", "DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere"]
    };
    let discord = UnixListener::bind(path("discord-ipc-0")).unwrap();
    discord.set_nonblocking(true).unwrap();
    std::fs::create_dir(path("ledgedeck")).unwrap();
    let config = "[[page]]\nname = \"a\"\n[discord]\nclient_id = \"1\"\n";
    std::fs::write(path("ledgedeck/config.toml"), config).unwrap();
    // A deck that keeps running is stopped, with status 124.
    let output = Command::new("timeout")
        .arg("10")
        .args(launcher)
        .arg(env!("CARGO_BIN_EXE_ledgedeck"))
        .args(arguments)
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("LANG", GERMAN)
        .env("HOME", directory.path())
        .env("XDG_RUNTIME_DIR", directory.path())
        .env("XDG_CONFIG_HOME", directory.path())
        .env("XDG_STATE_HOME", directory.path())
        .output()
        .unwrap();
    (output, discord.accept().is_ok())
}

/// The service then tries again. Discord takes only a few connections a minute,
/// so none may be spent on that.
#[test]
fn without_a_display_the_deck_ends_with_an_error() {
    let (output, reached) = start(&[], true);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("Fehler: Kein Bildschirm"), "{stderr}");
    assert!(!reached);
}

/// Without the bus nobody would notice that another deck is running already.
#[test]
fn without_a_session_bus_the_deck_ends_with_an_error() {
    let (output, reached) = start(&[], false);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("Sitzungsbus"), "{stderr}");
    assert!(!reached);
}

#[test]
fn the_settings_need_a_display_and_a_session_bus() {
    for (with_bus, reason) in [(true, "Fehler: Kein Bildschirm"), (false, "Sitzungsbus")] {
        let (output, _) = start(&["settings"], with_bus);
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(reason), "{stderr}");
    }
}

/// A crash would write the tokens to the disk. Programs that the deck starts may
/// allow themselves more, as they can under the service.
#[test]
fn a_crash_leaves_no_core_dump() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("ledgedeck/config.toml");
    std::fs::create_dir(config.parent().unwrap()).unwrap();
    // It waits for somebody to write into it, for as long as this test wants.
    let made = Command::new("mkfifo").arg(&config).status().unwrap();
    assert!(made.success());
    let most = "ulimit -S -c \"$(ulimit -H -c)\" && exec \"$@\"";
    for arguments in [
        &["ha", "list"][..],
        &["setup", "discord"],
        &["setup", "home-assistant"],
    ] {
        let mut program = Command::new("bash")
            .args(["-c", most, "bash", env!("CARGO_BIN_EXE_ledgedeck")])
            .args(arguments)
            .env_clear()
            .env("PATH", "/usr/bin")
            .env("XDG_RUNTIME_DIR", directory.path())
            .env("XDG_CONFIG_HOME", directory.path())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let of = |name: &str| std::fs::read_to_string(format!("/proc/{}/{name}", program.id()));
        let is_waiting = || {
            let command = of("cmdline").unwrap();
            command.contains("ledgedeck\0") && !command.starts_with("bash") && {
                // Opening the pipe is the only thing that it can wait for.
                of("wchan").is_ok_and(|place| place.contains("wait_for_partner"))
            }
        };
        let end = Instant::now() + Duration::from_secs(10);
        while !is_waiting() && Instant::now() < end {
            sleep(Duration::from_millis(5));
        }
        let limits = of("limits").unwrap();
        program.kill().unwrap();
        program.wait().unwrap();
        let core = limits
            .lines()
            .find(|line| line.contains("core file"))
            .unwrap();
        let values: Vec<_> = core.split_whitespace().skip(4).take(2).collect();
        let own = std::fs::read_to_string("/proc/self/limits").unwrap();
        let own = own.lines().find(|line| line.contains("core file")).unwrap();
        let hard = own.split_whitespace().nth(5).unwrap();
        assert_eq!(values, ["0", hard], "{arguments:?}: {core}");
    }
}
