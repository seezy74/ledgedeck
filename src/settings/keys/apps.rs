//! The installed programs, and which of them a key starts.

use gio_unix::DesktopAppInfo;
use gio_unix::prelude::*;
use gtk::{gio, glib};

use super::command::split;
use super::path::SearchPath;
use crate::config::Action;
use crate::fl;
use crate::settings::search::{fit, fold};

/// What the entry of a program says about files and addresses to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// `uwsm app` refuses to start it with anything.
    Nothing,
    /// Everything is given as it is.
    Files,
    /// What is no address becomes one of a file, `--private` as well.
    Addresses,
}

impl Takes {
    fn of(line: &str) -> Self {
        let words = split(line).unwrap_or_default();
        let has = |part: &str, whole: &str| {
            let mut words = words.iter();
            words.any(|word| word.contains(part) || word == whole)
        };
        if has("%u", "%U") {
            Self::Addresses
        } else if has("%f", "%F") {
            Self::Files
        } else {
            Self::Nothing
        }
    }
}

/// A program with an entry for launchers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// With the suffix `.desktop`.
    pub id: String,
    pub name: String,
    /// The name of an icon or the absolute path of a picture.
    pub icon: Option<String>,
    pub description: String,
    pub needs_terminal: bool,
    /// What the key has to launch.
    pub command: Vec<String>,
    /// What it can be given besides, for example an address.
    pub takes: Takes,
    /// The others are known only to recognise the keys that have them.
    is_shown: bool,
    path: String,
    /// The command line in the entry, `None` if it depends on more than itself.
    words: Option<Vec<String>>,
    /// To search in.
    folded_name: String,
    folded_other: String,
}

impl App {
    fn read(id: &str, info: &DesktopAppInfo) -> Option<Self> {
        let path = info.filename()?.into_os_string().into_string().ok()?;
        let name = info.name().to_string();
        let generic = info.generic_name().unwrap_or_default();
        let description = info.description().unwrap_or_else(|| generic.clone());
        let needs_terminal = info.boolean("Terminal");
        let words = info.string("Exec").and_then(|line| plain_words(&line));
        // More than a command line can say.
        let needs_uwsm = needs_terminal || info.has_key("Path");
        let command = match &words {
            _ if is_launchable_id(id) => vec![id.to_owned()],
            Some(words) if !needs_uwsm => words.clone(),
            _ => vec![path.clone()],
        };
        let keywords = info.keywords().join(" ");
        Some(Self {
            icon: info.icon().and_then(|icon| icon_text(&icon)),
            description: description.to_string(),
            takes: Takes::of(&info.string("Exec").unwrap_or_default()),
            needs_terminal,
            command,
            is_shown: info.should_show(),
            path,
            words,
            folded_name: fold(&name),
            folded_other: fold(&format!("{generic} {keywords} {id}")),
            id: id.to_owned(),
            name,
        })
    }

    fn is(&self, id: &str) -> bool {
        self.id == id || self.path == id
    }

    /// Whether it is what this program starts without arguments.
    fn belongs_to(&self, program: &str) -> bool {
        let words = self.words.as_deref().unwrap_or_default();
        let is_same = |word: &String| base_name(word) == base_name(program);
        words.first().is_some_and(is_same)
            && (words.len() == 1 || self.id.strip_suffix(SUFFIX) == Some(base_name(program)))
    }
}

const SUFFIX: &str = ".desktop";

/// Whether `uwsm app` takes this ID. It refuses those with spaces, which Steam
/// gives to its games.
fn is_launchable_id(id: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    id.bytes().next().is_some_and(is_plain)
        && id
            .bytes()
            .all(|byte| is_plain(byte) || matches!(byte, b'.' | b'-'))
}

/// The words of an entry's command line when it is started without files.
fn plain_words(line: &str) -> Option<Vec<String>> {
    const UNUSED: [&str; 11] = [
        "%f", "%F", "%u", "%U", "%i", "%d", "%D", "%n", "%N", "%v", "%m",
    ];
    let mut words = split(line).ok()?;
    words.retain(|word| !UNUSED.contains(&word.as_str()));
    // The rest stands for something that is not known here.
    let is_plain = words.iter().all(|word| !word.contains('%'));
    (is_plain && !words.is_empty()).then_some(words)
}

fn base_name(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

fn icon_text(icon: &gio::Icon) -> Option<String> {
    if let Some(themed) = icon.downcast_ref::<gio::ThemedIcon>() {
        return themed.names().first().map(ToString::to_string);
    }
    let file = icon.downcast_ref::<gio::FileIcon>()?.file();
    file.path()?.into_os_string().into_string().ok()
}

/// What a key starts.
#[derive(Debug, PartialEq, Eq)]
pub enum Program<'a> {
    App(&'a App),
    /// Something without an entry.
    Other,
    /// It cannot be started, with the reason.
    Missing(String),
}

/// All programs by name, and where the deck finds those without an entry.
#[derive(Debug, Default)]
pub struct Apps(pub(super) Vec<App>, pub(super) SearchPath);

impl Apps {
    pub fn installed() -> Self {
        let read = |info: gio::AppInfo| {
            let info = info.downcast::<DesktopAppInfo>().ok()?;
            App::read(&info.id()?, &info)
        };
        let apps = gio::AppInfo::all().into_iter().filter_map(read).collect();
        Self(Self::new(apps).0, SearchPath::of_deck())
    }

    fn new(mut apps: Vec<App>) -> Self {
        apps.sort_by(|a, b| (&a.folded_name, &a.id).cmp(&(&b.folded_name, &b.id)));
        Self(apps, SearchPath::default())
    }

    /// Programs with these names and icons.
    #[cfg(test)]
    pub fn with_icons(apps: &[(&str, &str)]) -> Self {
        let app = |(name, icon): &(&str, &str)| App {
            id: format!("{name}.desktop"),
            name: (*name).to_owned(),
            icon: Some((*icon).to_owned()),
            description: String::new(),
            takes: Takes::Addresses,
            needs_terminal: false,
            command: vec![format!("{name}.desktop")],
            is_shown: true,
            path: String::new(),
            words: None,
            folded_name: fold(name),
            folded_other: String::new(),
        };
        Self::new(apps.iter().map(app).collect())
    }

    pub fn shown(&self) -> impl Iterator<Item = &App> {
        self.0.iter().filter(|app| app.is_shown)
    }

    /// The ones to choose from, the best first.
    pub fn search<'a>(&'a self, query: &str) -> Vec<&'a App> {
        let query = fold(query);
        let fits = |app: &'a App| Some((fit(&query, &app.folded_name, &app.folded_other)?, app));
        let mut found: Vec<(_, &App)> = self.shown().filter_map(fits).collect();
        found.sort_by_key(|(fit, _)| *fit);
        found.into_iter().map(|(_, app)| app).collect()
    }

    /// The program of a key, `None` if the key starts none.
    pub fn program(&self, action: &Action) -> Option<Program<'_>> {
        let found = self.program_with(action, |program| self.1.has(program));
        let (Action::Launch { command } | Action::Run { command }) = action else {
            return found;
        };
        let program = command.first()?;
        if matches!(found, Some(Program::Missing(_)))
            && let Some(path) = glib::find_program_in_path(program)
        {
            let path = path.display().to_string();
            return Some(Program::Missing(fl!(
                "program-not-found",
                program = program,
                path = path
            )));
        }
        found
    }

    fn program_with(
        &self,
        action: &Action,
        is_installed: impl Fn(&str) -> bool,
    ) -> Option<Program<'_>> {
        let (command, is_launched) = match action {
            Action::Launch { command } => (command, true),
            Action::Run { command } => (command, false),
            Action::Workspace { .. } | Action::HideDeck | Action::Settings => return None,
        };
        let program = command.first()?;
        let missing =
            |name: &str| Some(Program::Missing(fl!("program-not-installed", name = name)));
        if !is_launched {
            return if is_installed(program) {
                Some(Program::Other)
            } else {
                missing(program)
            };
        }
        if let Some(app) = self.0.iter().find(|app| app.command == *command) {
            return Some(Program::App(app));
        }
        if let Some(id) = entry_id(program) {
            return match self.0.iter().find(|app| app.is(&id)) {
                Some(app) => Some(Program::App(app)),
                None => missing(base_name(&id)),
            };
        }
        if !is_installed(program) {
            return missing(program);
        }
        // Hidden ones only if nothing else fits.
        let apps = || self.shown().chain(&self.0);
        let same_line = apps().find(|app| app.words.as_ref() == Some(command));
        let app = same_line.or_else(|| apps().find(|app| app.belongs_to(program)));
        Some(app.map_or(Program::Other, Program::App))
    }
}

/// The entry that a launched word means, as `uwsm app` reads it: an ID or a path,
/// perhaps with one of its actions after a colon.
pub fn entry_id(word: &str) -> Option<String> {
    let action = word.split_once(".desktop:");
    let id = action.map(|(id, _)| format!("{id}{SUFFIX}"));
    id.or_else(|| word.ends_with(SUFFIX).then(|| word.to_owned()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::i18n::{Language, speak};

    struct Entries {
        directory: TempDir,
        apps: Vec<App>,
    }

    impl Entries {
        fn new() -> Self {
            Self {
                directory: tempfile::tempdir().unwrap(),
                apps: Vec::new(),
            }
        }

        /// `true` is a program that is always there, so that GIO takes the entry.
        fn add(mut self, id: &str, text: &str) -> Self {
            let path = self.path(id);
            fs::write(
                &path,
                format!("[Desktop Entry]\nType=Application\n{text}\n"),
            )
            .unwrap();
            let info = DesktopAppInfo::from_filename(&path).unwrap();
            self.apps.push(App::read(id, &info).unwrap());
            self
        }

        fn path(&self, id: &str) -> String {
            self.directory.path().join(id).display().to_string()
        }

        fn apps(&self) -> Apps {
            Apps::new(self.apps.clone())
        }
    }

    fn launch(words: &[&str]) -> Action {
        Action::Launch {
            command: words.iter().map(|&word| word.to_owned()).collect(),
        }
    }

    #[test]
    fn an_entry_becomes_a_program() {
        let entries = Entries::new()
            .add(
                "org.chromium.Chromium.desktop",
                "Name=Chromium\nGenericName=Webbrowser\nIcon=chromium\nExec=true %U",
            )
            .add(
                "b.desktop",
                "Name=B\nComment=Zeigt Prozesse\nIcon=/opt/b/icon.png\nExec=true\nTerminal=true",
            );
        let [chromium, b] = &entries.apps[..] else {
            panic!("two entries");
        };
        assert_eq!(chromium.name, "Chromium");
        assert_eq!(chromium.icon.as_deref(), Some("chromium"));
        assert_eq!(chromium.description, "Webbrowser");
        assert_eq!(chromium.command, ["org.chromium.Chromium.desktop"]);
        assert!(!chromium.needs_terminal);
        assert_eq!(b.icon.as_deref(), Some("/opt/b/icon.png"));
        assert_eq!(b.description, "Zeigt Prozesse");
        // uwsm opens the terminal.
        assert!(b.needs_terminal);
        assert_eq!(b.command, ["b.desktop"]);
    }

    #[test]
    fn an_entry_says_what_it_takes() {
        for (line, takes) in [
            ("brave %U", Takes::Addresses),
            ("okular --new %u", Takes::Addresses),
            ("gimp %F", Takes::Files),
            ("mpv --player=%f", Takes::Files),
            ("btop", Takes::Nothing),
            // They stand for something else.
            ("odd --name=%c %i", Takes::Nothing),
        ] {
            assert_eq!(Takes::of(line), takes, "{line}");
        }
    }

    /// Steam creates such entries for its games.
    #[test]
    fn an_id_that_uwsm_refuses_is_replaced_by_its_command() {
        let steam = "Exec=true steam://rungameid/1";
        let entries = Entries::new()
            .add("Mein Spiel.desktop", &format!("Name=Mein Spiel\n{steam}"))
            .add("In a terminal.desktop", "Name=T\nExec=true\nTerminal=true")
            .add("With its name.desktop", "Name=N\nExec=true --caption %c");
        let commands: Vec<_> = entries.apps.iter().map(|app| app.command.clone()).collect();
        assert_eq!(commands[0], ["true", "steam://rungameid/1"]);
        // Only uwsm knows how; it takes the path, but complains about the name.
        assert_eq!(commands[1], [entries.path("In a terminal.desktop")]);
        assert_eq!(commands[2], [entries.path("With its name.desktop")]);

        let apps = entries.apps();
        for app in &entries.apps {
            let action = Action::Launch {
                command: app.command.clone(),
            };
            let program = apps.program_with(&action, |_| true);
            assert_eq!(program, Some(Program::App(app)));
        }
    }

    #[test]
    fn hidden_programs_are_not_offered_but_recognised() {
        let entries = Entries::new()
            .add("url.desktop", "Name=Handler\nExec=true\nNoDisplay=true")
            .add("x.desktop", "Name=X\nExec=true");
        let apps = entries.apps();
        let names: Vec<_> = apps.search("").iter().map(|app| &app.name).collect();
        assert_eq!(names, ["X"]);
        let program = apps.program_with(&launch(&["url.desktop"]), |_| false);
        assert_eq!(program, Some(Program::App(&entries.apps[0])));
    }

    #[test]
    fn programs_are_found_by_more_than_their_name() {
        let entries = Entries::new()
            .add("org.gnome.Calculator.desktop", "Name=Rechner\nExec=true")
            .add(
                "chromium.desktop",
                "Name=Chromium\nGenericName=Webbrowser\nKeywords=Internet;WWW;\nExec=true",
            )
            .add("mu.desktop", "Name=Müsli\nExec=true")
            .add("a.desktop", "Name=Alt Rechner\nExec=true")
            .add("w.desktop", "Name=Wetter\nExec=true");
        let apps = entries.apps();
        let search = |query: &str| -> Vec<_> {
            let found = apps.search(query);
            found.iter().map(|app| app.name.clone()).collect()
        };
        assert_eq!(search("rech"), ["Rechner", "Alt Rechner"]);
        assert_eq!(search("MUSLI"), ["Müsli"]);
        assert_eq!(search("calculator"), ["Rechner"]);
        // The name counts more than a keyword or the generic name.
        assert_eq!(search("w"), ["Wetter", "Chromium"]);
        assert_eq!(search("internet"), ["Chromium"]);
        assert_eq!(
            search(""),
            ["Alt Rechner", "Chromium", "Müsli", "Rechner", "Wetter"]
        );
        assert!(search("nichts").is_empty());
    }

    #[test]
    fn a_plain_program_name_is_recognised() {
        let entries = Entries::new()
            .add("game.desktop", "Name=Ein Spiel\nExec=true steam://1")
            .add("true.desktop", "Name=Steam\nExec=/usr/bin/true --url %u")
            .add("other.desktop", "Name=Anderes\nExec=false");
        let apps = entries.apps();
        let name = |words: &[&str]| match apps.program_with(&launch(words), |_| true) {
            Some(Program::App(app)) => app.name.clone(),
            other => format!("{other:?}"),
        };
        assert_eq!(name(&["true"]), "Steam");
        assert_eq!(name(&["/usr/bin/true", "--big"]), "Steam");
        assert_eq!(name(&["true", "steam://1"]), "Ein Spiel");
        assert_eq!(name(&["false"]), "Anderes");
        assert_eq!(name(&["true.desktop:neues-fenster"]), "Steam");
        assert_eq!(name(&["script.sh"]), "Some(Other)");
    }

    #[test]
    fn a_missing_program_is_named() {
        let _german = speak(Language::De);
        let apps = Entries::new().add("a.desktop", "Name=A\nExec=true").apps();
        let missing = |action: &Action| match apps.program_with(action, |name| name == "sh") {
            Some(Program::Missing(reason)) => reason,
            other => format!("{other:?}"),
        };
        let run = |program: &str| Action::Run {
            command: vec![program.into()],
        };
        assert_eq!(
            missing(&launch(&["firefox"])),
            "„firefox“ ist nicht installiert."
        );
        let reason = missing(&launch(&["org.x.Y.desktop"]));
        assert_eq!(reason, "„org.x.Y.desktop“ ist nicht installiert.");
        let reason = missing(&launch(&["/home/u/Alt es.desktop"]));
        assert_eq!(reason, "„Alt es.desktop“ ist nicht installiert.");
        assert_eq!(
            missing(&run("noctalia")),
            "„noctalia“ ist nicht installiert."
        );
        assert_eq!(missing(&run("sh")), "Some(Other)");
        assert_eq!(apps.program(&Action::HideDeck), None);
    }

    /// It is somewhere in the search path of a terminal.
    #[test]
    fn a_program_that_only_the_deck_does_not_find_needs_its_whole_path() {
        let _german = speak(Language::De);
        let path = SearchPath::from(&["PATH=/nowhere".to_owned()]);
        let apps = Apps(Vec::new(), path);
        for action in [
            launch(&["sh"]),
            Action::Run {
                command: vec!["sh".into()],
            },
        ] {
            let Some(Program::Missing(reason)) = apps.program(&action) else {
                panic!("found");
            };
            assert!(reason.contains("vollen Pfad: /"), "{reason}");
            assert!(!reason.contains("installiert"), "{reason}");
        }
    }

    #[test]
    fn only_ids_as_uwsm_knows_them_are_launched_as_such() {
        for id in ["steam.desktop", "org.kde.dolphin.desktop", "_a-1.desktop"] {
            assert!(is_launchable_id(id), "{id}");
        }
        for id in [
            "Mein Spiel.desktop",
            "a'b.desktop",
            ".a.desktop",
            "ü.desktop",
            "",
        ] {
            assert!(!is_launchable_id(id), "{id}");
        }
    }
}
