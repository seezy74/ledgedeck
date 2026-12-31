//! What a key can do: what is on offer for a new one, and what an existing one
//! does in words.

use super::apps::{App, Apps, Program, Takes, entry_id};
use super::command::{join, split};
use super::rules::{Choice, short_name};
use crate::config::Action;
use crate::fl;

const TERMINAL: &str = "utilities-terminal-symbolic";

/// The kinds of actions, in the order of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Program,
    Workspace,
    Noctalia,
    Command,
    Deck,
}

impl Kind {
    pub fn name(self) -> String {
        match self {
            Self::Program => fl!("action-program"),
            Self::Workspace => fl!("action-workspace"),
            Self::Noctalia => "Noctalia".to_owned(),
            Self::Command => fl!("action-command"),
            Self::Deck => "Deck".to_owned(),
        }
    }
}

/// Something that a key does with one click.
#[derive(Debug)]
pub struct Offer {
    pub name: fn() -> String,
    pub description: fn() -> String,
    /// Has to fit on a key of the deck.
    label: fn() -> String,
    pub icon: &'static str,
    kind: OfferKind,
}

#[derive(Debug)]
enum OfferKind {
    Run(&'static [&'static str]),
    HideDeck,
    Settings,
}

const DECK: [Offer; 2] = [
    Offer {
        name: || fl!("offer-hide"),
        description: || fl!("offer-hide-hint"),
        label: || fl!("offer-hide"),
        icon: "view-conceal-symbolic",
        kind: OfferKind::HideDeck,
    },
    Offer {
        name: || fl!("offer-settings"),
        description: || fl!("offer-settings-hint"),
        label: || fl!("offer-settings"),
        icon: "applications-system-symbolic",
        kind: OfferKind::Settings,
    },
];

/// The commands are those of Noctalia 5 and hyprpicker.
const NOCTALIA: [Offer; 10] = [
    Offer {
        name: || fl!("offer-control"),
        description: || fl!("offer-control-hint"),
        label: || fl!("offer-control"),
        icon: "preferences-system-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "panel-toggle", "control-center"]),
    },
    Offer {
        name: || fl!("offer-notifications"),
        description: || fl!("offer-notifications-hint"),
        label: || fl!("offer-notifications-label"),
        icon: "preferences-system-notifications-symbolic",
        kind: OfferKind::Run(&[
            "noctalia",
            "msg",
            "panel-toggle",
            "control-center",
            "notifications",
        ]),
    },
    Offer {
        name: || fl!("offer-launcher"),
        description: || fl!("offer-launcher-hint"),
        label: || fl!("offer-launcher"),
        icon: "system-search-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "panel-toggle", "launcher"]),
    },
    Offer {
        name: || fl!("offer-clipboard"),
        description: || fl!("offer-clipboard-hint"),
        label: || fl!("offer-clipboard"),
        icon: "edit-paste-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "panel-toggle", "clipboard"]),
    },
    Offer {
        name: || fl!("offer-region"),
        description: || fl!("offer-region-hint"),
        label: || fl!("offer-region-label"),
        icon: "applets-screenshooter-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "screenshot-region"]),
    },
    Offer {
        name: || fl!("offer-screen"),
        description: || fl!("offer-screen-hint"),
        label: || fl!("offer-screen-label"),
        icon: "view-fullscreen-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "screenshot-fullscreen"]),
    },
    Offer {
        name: || fl!("offer-color"),
        description: || fl!("offer-color-hint"),
        label: || fl!("offer-color-label"),
        icon: "color-select-symbolic",
        kind: OfferKind::Run(&["hyprpicker", "-a", "-n"]),
    },
    Offer {
        name: || fl!("offer-awake"),
        description: || fl!("offer-awake-hint"),
        label: || fl!("offer-awake"),
        icon: "display-brightness-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "caffeine-toggle"]),
    },
    Offer {
        name: || fl!("offer-lock"),
        description: || fl!("offer-lock-hint"),
        label: || fl!("offer-lock"),
        icon: "system-lock-screen-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "session", "lock"]),
    },
    Offer {
        name: || fl!("offer-session"),
        description: || fl!("offer-session-hint"),
        label: || fl!("offer-session"),
        icon: "system-shutdown-symbolic",
        kind: OfferKind::Run(&["noctalia", "msg", "panel-toggle", "session"]),
    },
];

impl Offer {
    fn action(&self) -> Action {
        match self.kind {
            OfferKind::Run(words) => Action::Run {
                command: words.iter().map(|&word| word.to_owned()).collect(),
            },
            OfferKind::HideDeck => Action::HideDeck,
            OfferKind::Settings => Action::Settings,
        }
    }

    pub fn choice(&self) -> Choice {
        Choice {
            label: (self.label)(),
            icon: self.icon.into(),
            action: self.action(),
            is_typed: false,
        }
    }
}

pub fn deck() -> impl Iterator<Item = &'static Offer> {
    DECK.iter()
}

/// The ones whose program is installed.
pub fn noctalia(apps: &Apps) -> impl Iterator<Item = &'static Offer> {
    let is_missing = |offer: &Offer| {
        matches!(
            apps.program(&offer.action()),
            Some(Program::Missing(_)) | None
        )
    };
    NOCTALIA.iter().filter(move |offer| !is_missing(offer))
}

pub fn app(app: &App) -> Choice {
    Choice {
        label: short_name(&app.name),
        icon: app
            .icon
            .clone()
            .unwrap_or_else(|| "application-x-executable".into()),
        action: Action::Launch {
            command: app.command.clone(),
        },
        is_typed: false,
    }
}

/// A workspace by its number or name.
pub fn workspace(text: &str) -> Result<Choice, String> {
    let name = text.trim();
    let first = name.chars().next().ok_or_else(|| fl!("workspace-empty"))?;
    let capital = first.to_uppercase();
    let label = if name.bytes().all(|byte| byte.is_ascii_digit()) {
        fl!("workspace-number", number = name)
    } else {
        capital.clone().chain(name.chars().skip(1)).collect()
    };
    let icon = if name.chars().count() <= 2 {
        name.to_owned()
    } else {
        capital.take(2).collect()
    };
    Ok(Choice {
        label: short_name(&label),
        icon,
        action: Action::Workspace { name: name.into() },
        is_typed: false,
    })
}

/// The command as a line to edit, empty if the key has none that was typed.
pub fn command_line(action: Option<&Action>) -> String {
    match action {
        Some(Action::Run { command }) => join(command),
        Some(Action::Launch { command }) if !is_entry(command) => join(command),
        _ => String::new(),
    }
}

fn is_entry(command: &[String]) -> bool {
    command.first().is_some_and(|word| entry_id(word).is_some())
}

/// What a program gets besides its entry, as a line to edit. `None` if the key
/// starts nothing by an entry.
pub fn arguments(action: &Action) -> Option<String> {
    match action {
        Action::Launch { command } if is_entry(command) => Some(join(&command[1..])),
        _ => None,
    }
}

pub fn set_arguments(action: &mut Action, line: &str) -> Result<(), String> {
    let new = split(line).map_err(|error| error.to_string())?;
    match action {
        Action::Launch { command } if is_entry(command) => {
            command.splice(1.., new);
            Ok(())
        }
        _ => Err(fl!("key-no-program")),
    }
}

/// Another program gets the same arguments, if it takes any.
pub fn keep_arguments(choice: &mut Choice, before: &Action, apps: &Apps) {
    let takes_some = match apps.program(&choice.action) {
        Some(Program::App(app)) => app.takes != Takes::Nothing,
        _ => false,
    };
    if let (Action::Launch { command: old }, Action::Launch { command: new }) =
        (before, &mut choice.action)
        && is_entry(old)
        && is_entry(new)
        && takes_some
    {
        new.extend_from_slice(&old[1..]);
    }
}

/// Why `uwsm app` cannot start the program with these arguments, and what to do.
fn refused(app: &App, command: &[String]) -> Option<(String, String)> {
    let (entry, arguments) = command.split_first()?;
    // Its actions have lines of their own.
    if arguments.is_empty() || !entry.ends_with(".desktop") {
        return None;
    }
    let is_option = |argument: &&String| argument.starts_with('-');
    let name = &app.name;
    match app.takes {
        Takes::Nothing => Some((
            fl!("program-takes-nothing", name = name),
            fl!("program-takes-nothing-advice"),
        )),
        Takes::Addresses => {
            let option = arguments.iter().find(is_option)?;
            Some((
                fl!("program-takes-no-option", name = name, option = option),
                fl!("program-takes-no-option-advice"),
            ))
        }
        Takes::Files => None,
    }
}

/// A typed command. If the line came from a program that is launched, it still is
/// one: launched programs belong to the session, commands to the deck.
pub fn command(line: &str, before: Option<&Action>) -> Result<Choice, String> {
    let command = split(line).map_err(|error| error.to_string())?;
    let program = command.first().map(|program| program.trim());
    let program = program.filter(|program| !program.is_empty());
    let program = program.ok_or_else(|| fl!("config-command-empty"))?;
    let name = program.rsplit('/').find(|part| !part.is_empty());
    let label = short_name(name.unwrap_or(program));
    let is_launched = matches!(before, Some(Action::Launch { command }) if !is_entry(command));
    Ok(Choice {
        label,
        icon: TERMINAL.into(),
        action: if is_launched {
            Action::Launch { command }
        } else {
            Action::Run { command }
        },
        is_typed: true,
    })
}

/// What a key does, for the editor.
#[derive(Debug, PartialEq, Eq)]
pub struct Description {
    pub kind: Kind,
    pub name: String,
    /// The command line if the name does not say it all.
    pub detail: Option<String>,
    /// Why it cannot work.
    pub problem: Option<String>,
    /// What to do about it.
    pub advice: String,
    /// See [`arguments`].
    pub arguments: Option<String>,
}

pub fn describe(action: &Action, apps: &Apps) -> Description {
    let program = apps.program(action);
    let problem = match &program {
        Some(Program::Missing(reason)) => Some((reason.clone(), fl!("program-missing-advice"))),
        Some(Program::App(app)) => match action {
            Action::Launch { command } => refused(app, command),
            _ => None,
        },
        _ => None,
    };
    let (problem, advice) = problem.unzip();
    let offer = |offers: &[Offer]| {
        let offer = offers.iter().find(|offer| offer.action() == *action);
        offer.map(|offer| (offer.name)())
    };
    let (kind, name, detail) = match action {
        Action::Launch { command } => match program {
            Some(Program::App(app)) => {
                let is_all = command.len() == 1 || app.command == *command;
                let detail = (!is_all).then(|| join(command));
                (Kind::Program, app.name.clone(), detail)
            }
            _ => (Kind::Program, join(command), None),
        },
        Action::Run { command } => match offer(&NOCTALIA) {
            Some(name) => (Kind::Noctalia, name, None),
            None => (Kind::Command, join(command), None),
        },
        Action::Workspace { name } => (Kind::Workspace, name.clone(), None),
        Action::HideDeck | Action::Settings => (Kind::Deck, offer(&DECK).unwrap_or_default(), None),
    };
    Description {
        kind,
        name,
        detail,
        problem,
        advice: advice.unwrap_or_default(),
        arguments: arguments(action),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{default_text, parse};
    use crate::i18n::{Language, speak};
    use crate::settings::keys::rules::check_name;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }

    fn run(command: &[&str]) -> Action {
        Action::Run {
            command: words(command),
        }
    }

    fn launch(command: &[&str]) -> Action {
        Action::Launch {
            command: words(command),
        }
    }

    /// Whoever adds one that is in the first configuration already gets the same.
    #[test]
    fn the_keys_of_the_first_configuration_are_those_on_offer() {
        for language in [Language::En, Language::De] {
            let _language = speak(language);
            let config = parse(default_text(language)).unwrap();
            for key in &config.pages[1].keys {
                let choice = match &key.action {
                    Action::Workspace { name } => workspace(name).unwrap(),
                    action => {
                        let offer = DECK.iter().find(|offer| offer.action() == *action);
                        offer.expect("on offer").choice()
                    }
                };
                assert_eq!((&choice.label, &choice.icon), (&key.label, &key.icon));
            }
        }
    }

    /// These commands have proved themselves on the deck.
    #[test]
    fn the_commands_for_noctalia_are_the_known_ones() {
        let _german = speak(Language::De);
        for (command, label) in [
            ("noctalia msg screenshot-region", "Bereich"),
            ("noctalia msg screenshot-fullscreen", "Vollbild"),
            ("hyprpicker -a -n", "Pipette"),
            (
                "noctalia msg panel-toggle control-center",
                "Kontrollzentrum",
            ),
            ("noctalia msg caffeine-toggle", "Wachhalten"),
            ("noctalia msg session lock", "Sperren"),
        ] {
            let command = split(command).unwrap();
            let action = Action::Run { command };
            let mut offers = NOCTALIA.iter();
            let offer = offers.find(|offer| offer.action() == action);
            assert_eq!(offer.expect("on offer").choice().label, label);
        }
    }

    #[test]
    fn a_workspace_has_a_number_or_a_name() {
        let choice = |text: &str| {
            let choice = workspace(text).unwrap();
            let Action::Workspace { name } = choice.action else {
                panic!("no workspace");
            };
            (name, choice.label, choice.icon)
        };
        let expected =
            |name: &str, label: &str, icon: &str| (name.into(), label.into(), icon.into());
        assert_eq!(choice(" 3 "), expected("3", "Workspace 3", "3"));
        assert_eq!(choice("12"), expected("12", "Workspace 12", "12"));
        assert_eq!(choice("123"), expected("123", "Workspace 123", "1"));
        assert_eq!(choice("gaming"), expected("gaming", "Gaming", "G"));
        assert_eq!(choice("übung"), expected("übung", "Übung", "Ü"));
        assert!(workspace(" ").unwrap_err().contains("empty"));
        check_name(&choice(&"lang ".repeat(20)).1).unwrap();
    }

    #[test]
    fn a_typed_command_says_what_is_wrong_with_it() {
        let typed = command("/usr/bin/notify-send 'Hallo Welt'", None).unwrap();
        assert_eq!(typed.action, run(&["/usr/bin/notify-send", "Hallo Welt"]));
        assert_eq!(typed.label, "notify-send");
        assert!(typed.is_typed);
        assert!(command("a 'b", None).unwrap_err().contains('\''));
        for empty in ["", "  ", "''", "' ' a"] {
            assert_eq!(command(empty, None), Err("The command is empty.".into()));
        }
    }

    #[test]
    fn a_launched_program_stays_one_when_its_command_is_edited() {
        let old = launch(&["brave"]);
        assert_eq!(command_line(Some(&old)), "brave");
        let new = command("brave --incognito", Some(&old)).unwrap();
        assert_eq!(new.action, launch(&["brave", "--incognito"]));

        // An entry is nothing to type; what is typed instead is a command.
        let old = launch(&["brave-browser.desktop"]);
        assert_eq!(command_line(Some(&old)), "");
        assert_eq!(
            command("brave", Some(&old)).unwrap().action,
            run(&["brave"])
        );
        assert_eq!(command_line(Some(&run(&["a", "b c"]))), "a 'b c'");
        assert_eq!(command_line(Some(&Action::HideDeck)), "");
        assert_eq!(command_line(None), "");
    }

    fn entry(id: &str, takes: Takes) -> App {
        let mut apps = Apps::with_icons(&[(id, "")]);
        let mut app = apps.0.remove(0);
        app.takes = takes;
        app
    }

    #[test]
    fn the_arguments_of_an_entry_are_a_line_to_edit() {
        let brave = launch(&["brave.desktop", "https://a.de", "b c"]);
        assert_eq!(arguments(&brave), Some("https://a.de 'b c'".into()));
        assert_eq!(arguments(&launch(&["brave.desktop"])), Some(String::new()));
        // Here they are part of the command.
        assert_eq!(arguments(&launch(&["brave", "a"])), None);
        assert_eq!(arguments(&run(&["brave.desktop", "a"])), None);
        assert_eq!(arguments(&Action::HideDeck), None);

        let mut action = brave.clone();
        set_arguments(&mut action, " 'x y'  z ").unwrap();
        assert_eq!(action, launch(&["brave.desktop", "x y", "z"]));
        let reason = set_arguments(&mut action, "a 'b").unwrap_err();
        assert!(reason.contains('\''), "{reason}");
        assert_eq!(action, launch(&["brave.desktop", "x y", "z"]));
        set_arguments(&mut action, " ").unwrap();
        assert_eq!(action, launch(&["brave.desktop"]));
        set_arguments(&mut Action::HideDeck, "a").unwrap_err();
    }

    #[test]
    fn another_program_keeps_the_arguments_if_it_takes_any() {
        let apps = vec![
            entry("chromium", Takes::Addresses),
            entry("btop", Takes::Nothing),
        ];
        let apps = Apps(apps, Default::default());
        let before = launch(&["brave.desktop", "https://a.de"]);
        let choose = |index: usize, before: &Action| {
            let mut choice = app(&apps.0[index]);
            keep_arguments(&mut choice, before, &apps);
            choice.action
        };
        let expected = launch(&["chromium.desktop", "https://a.de"]);
        assert_eq!(choose(0, &before), expected);
        assert_eq!(choose(1, &before), launch(&["btop.desktop"]));
        // What belongs to a command is not for others.
        let before = launch(&["brave", "https://a.de"]);
        assert_eq!(choose(0, &before), launch(&["chromium.desktop"]));
        let mut choice = command("sh", None).unwrap();
        keep_arguments(&mut choice, &launch(&["a.desktop", "b"]), &apps);
        assert_eq!(choice.action, run(&["sh"]));
    }

    #[test]
    fn arguments_that_cannot_work_are_a_problem() {
        let apps = vec![
            entry("brave", Takes::Addresses),
            entry("btop", Takes::Nothing),
            entry("gimp", Takes::Files),
        ];
        let apps = Apps(apps, Default::default());
        let problem = |words: &[&str]| describe(&launch(words), &apps).problem;
        assert_eq!(problem(&["brave.desktop", "https://a.de", "/tmp"]), None);
        assert_eq!(problem(&["btop.desktop"]), None);
        assert_eq!(problem(&["gimp.desktop", "--new"]), None);
        let switch = problem(&["brave.desktop", "--incognito"]).unwrap();
        assert!(switch.contains("“--incognito”"), "{switch}");
        let refused = problem(&["btop.desktop", "x"]).unwrap();
        assert!(refused.contains("btop"), "{refused}");
        // Nothing is known about this action of the entry.
        assert_eq!(problem(&["btop.desktop:more", "x"]), None);
    }

    #[test]
    fn an_action_is_described_in_words() {
        let apps = Apps::default();
        let describe = |action: &Action| {
            let description = describe(action, &apps);
            (description.kind, description.name)
        };
        let lock = run(&["noctalia", "msg", "session", "lock"]);
        let workspace = Action::Workspace { name: "3".into() };
        for (language, kinds, names) in [
            (
                Language::En,
                ["Program", "Workspace", "Noctalia", "Command", "Deck"],
                ["Lock", "Hide deck", "Settings"],
            ),
            (
                Language::De,
                ["Programm", "Workspace", "Noctalia", "Befehl", "Deck"],
                ["Sperren", "Deck ausblenden", "Einstellungen"],
            ),
        ] {
            let _language = speak(language);
            for (action, kind, name) in [
                (&launch(&["sh"]), Kind::Program, "sh"),
                (&workspace, Kind::Workspace, "3"),
                (&lock, Kind::Noctalia, names[0]),
                (&run(&["sh", "a b"]), Kind::Command, "sh 'a b'"),
                (&Action::HideDeck, Kind::Deck, names[1]),
                (&Action::Settings, Kind::Deck, names[2]),
            ] {
                assert_eq!(describe(action), (kind, name.to_owned()));
                assert_eq!(kind.name(), kinds[kind as usize]);
            }
        }
    }

    /// The names go to the configuration as they are at this moment.
    #[test]
    fn what_is_on_offer_has_a_short_name_for_the_key_in_every_language() {
        for language in [Language::En, Language::De] {
            let _language = speak(language);
            for offer in NOCTALIA.iter().chain(&DECK) {
                let label = offer.choice().label;
                assert_eq!(check_name(&label).as_ref(), Ok(&label));
                assert!(label.chars().count() <= 15, "{label}");
                assert!(!(offer.description)().is_empty());
            }
        }
        let (choose, name) = (|| DECK[0].choice().label, "Hide deck");
        let german = speak(Language::De);
        assert_eq!(choose(), "Deck ausblenden");
        drop(german);
        assert_eq!(choose(), name);
    }

    #[test]
    fn a_missing_program_is_a_problem() {
        let gone = "ledgedeck-no-such-program";
        let description = describe(&launch(&[gone]), &Apps::default());
        assert!(description.problem.unwrap().contains(gone));
        let description = describe(&Action::HideDeck, &Apps::default());
        assert_eq!(description.problem, None);
    }
}
