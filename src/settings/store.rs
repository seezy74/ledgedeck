//! The configuration as the settings window has it: with changes that are not
//! written yet, and with every step back and forward. Knows neither GTK nor when
//! or on which thread the file is written.

use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

use super::title::Title;
use crate::config::{
    self, ApplyError, Config, ConfigError, Home, Key, SessionBackup, merge, validate,
};
use crate::fl;

/// The file is written once nothing has changed for this long.
const QUIET: Duration = Duration::from_millis(300);
/// Changes of the same field are one step as long as no pause is longer.
const SAME_STEP: Duration = Duration::from_secs(1);
const MAX_STEPS: usize = 200;

/// What the content of the file means for the window.
#[derive(Debug, PartialEq)]
pub enum External {
    /// Nothing new, such as after an own change.
    Same,
    /// The window now has what is in the file. All steps are gone.
    Reloaded,
    /// The same, but only the address or the application ID is another one, such as
    /// after a login. The steps are still there and have it as well.
    NewLogin,
    /// The file has changed and so has the window. See [`Store::resolve`].
    Conflict,
    /// Nothing can be changed until the file is valid again. Changes that are
    /// not written yet are kept for then.
    Broken(ConfigError),
}

/// Why the current configuration is not in the file and will not be soon.
#[derive(Debug, PartialEq)]
pub enum Problem<'a> {
    Broken(&'a ConfigError),
    Conflict,
    /// There is no file any more. See [`Store::lost`].
    Gone,
    /// Writing has failed, with this message. The next change tries again.
    NotWritten(&'a str),
}

/// Which text wins after the file has been changed from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    File,
    /// The change that is not written yet, made to what is in the file now.
    Mine,
}

#[derive(Debug, Clone)]
struct State {
    id: u64,
    config: Config,
    /// The exact text, if the file has ever had it.
    text: Option<String>,
}

/// A state and the change that has led to it. The first one has none.
#[derive(Debug)]
struct Step {
    title: Option<Title>,
    state: State,
    /// The ID of its first state. Typing in one field gives a step several of
    /// them in a row, and any of them may have been written.
    first: u64,
}

impl Step {
    fn new(title: Option<Title>, state: State) -> Self {
        let first = state.id;
        Self {
            title,
            state,
            first,
        }
    }
}

#[derive(Debug)]
enum Trouble {
    Broken(ConfigError),
    /// What is in the file.
    Conflict(Config),
    /// The file is no longer what it was, and nobody has read it since.
    Unread,
}

/// Why the last write has failed.
#[derive(Debug, PartialEq)]
enum Failure {
    Gone,
    /// As a sentence.
    Other(String),
}

impl From<&ApplyError> for Failure {
    fn from(error: &ApplyError) -> Self {
        match error {
            ApplyError::Io(cause) if cause.kind() == ErrorKind::NotFound => Self::Gone,
            error => Self::Other(explain(error)),
        }
    }
}

/// What a change has changed, if it is a single thing.
#[derive(Debug, Clone, PartialEq)]
enum Field {
    PageName(usize),
    Label(usize, usize),
    Icon(usize, usize),
    Hold(usize, usize),
    Action(usize, usize),
    DiscordId,
    HomeUrl,
    HomeName(String),
}

pub struct Store {
    /// What the file had when it was last read or written.
    file: State,
    /// Never empty.
    steps: Vec<Step>,
    position: usize,
    next_id: u64,
    last_edit: Option<(Instant, Field)>,
    /// When a change may be written.
    due: Instant,
    /// What is being written right now.
    writing: Option<State>,
    failure: Option<Failure>,
    trouble: Option<Trouble>,
    backup: SessionBackup,
}

impl Store {
    /// With what is in the file. Until that is valid there are no pages.
    pub fn new(config: Result<Config, ConfigError>) -> Self {
        let (config, trouble) = match config {
            Ok(config) => (config, None),
            Err(error) => {
                let nothing = Config {
                    pages: Vec::new(),
                    discord_client_id: None,
                    home: None,
                };
                (nothing, Some(Trouble::Broken(error)))
            }
        };
        let file = State {
            id: 0,
            config,
            text: None,
        };
        Self {
            steps: vec![Step::new(None, file.clone())],
            file,
            position: 0,
            next_id: 1,
            last_edit: None,
            due: Instant::now(),
            writing: None,
            failure: None,
            trouble,
            backup: SessionBackup::default(),
        }
    }

    pub fn current(&self) -> &Config {
        &self.state().config
    }

    fn state(&self) -> &State {
        &self.steps[self.position].state
    }

    fn new_state(&mut self, config: Config) -> State {
        let id = self.next_id;
        self.next_id += 1;
        State {
            id,
            config,
            text: None,
        }
    }

    pub fn problem(&self) -> Option<Problem<'_>> {
        match &self.trouble {
            Some(Trouble::Broken(error)) => Some(Problem::Broken(error)),
            Some(Trouble::Conflict(_)) => Some(Problem::Conflict),
            _ => self.failure.as_ref().map(|failure| match failure {
                Failure::Gone => Problem::Gone,
                Failure::Other(reason) => Problem::NotWritten(reason),
            }),
        }
    }

    /// The title for everything that is not written yet as a single step. That of
    /// the last change only if that alone leads there from the file. The file may
    /// also have what was undone, or a step that has been replaced since.
    fn pending_title(&self) -> Title {
        let step = &self.steps[self.position];
        let before = self.position.checked_sub(1);
        let is_single = before.is_some_and(|before| {
            let is_begun = (step.first..step.state.id).contains(&self.file.id);
            self.steps[before].state.id == self.file.id || is_begun
        });
        let title = step.title.clone().filter(|_| is_single);
        title.unwrap_or(Title::Several)
    }

    /// Different after every change of the current configuration.
    pub fn revision(&self) -> u64 {
        self.state().id
    }

    /// Whether changes are possible at the moment.
    pub fn is_editable(&self) -> bool {
        matches!(self.trouble, None | Some(Trouble::Unread))
    }

    /// Whether the current configuration is certain to be in the file.
    pub fn is_saved(&self) -> bool {
        self.writing.is_none() && !self.has_changes()
    }

    fn has_changes(&self) -> bool {
        self.state().id != self.file.id
    }

    /// Changes the configuration. The title names the step for the user. An invalid
    /// result is refused, by the rules of the file.
    pub fn change(
        &mut self,
        title: Title,
        change: impl FnOnce(&mut Config),
    ) -> Result<(), ConfigError> {
        self.change_at(Instant::now(), title, change)
    }

    fn change_at(
        &mut self,
        now: Instant,
        title: Title,
        change: impl FnOnce(&mut Config),
    ) -> Result<(), ConfigError> {
        if !self.is_editable() {
            return Err(ConfigError {
                line: None,
                reason: fl!("file-locked"),
            });
        }
        let mut config = self.current().clone();
        change(&mut config);
        if config == *self.current() {
            return Ok(());
        }
        validate(&config)?;
        let field = changed_field(self.current(), &config);
        self.failure = None;
        self.due = now + QUIET;
        self.steps.truncate(self.position + 1);
        let goes_on = self.steps[self.position].title.as_ref() == Some(&title)
            && self.last_edit.as_ref().is_some_and(|(then, last)| {
                field.as_ref() == Some(last) && now.duration_since(*then) <= SAME_STEP
            });
        if goes_on && *self.current_before() == config {
            self.steps.pop();
            self.position -= 1;
            self.last_edit = None;
            return Ok(());
        }
        let state = self.new_state(config);
        if goes_on {
            self.steps[self.position].state = state;
        } else {
            self.steps.push(Step::new(Some(title), state));
            // The first one is no step.
            let extra = self.steps.len().saturating_sub(MAX_STEPS + 1);
            self.steps.drain(..extra);
            self.position = self.steps.len() - 1;
        }
        self.last_edit = field.map(|field| (now, field));
        Ok(())
    }

    /// Only during a step, which therefore exists.
    fn current_before(&self) -> &Config {
        &self.steps[self.position - 1].state.config
    }

    /// The title of the step that [`undo`](Self::undo) takes back.
    pub fn undo_title(&self) -> Option<&Title> {
        let title = self.steps[self.position].title.as_ref();
        title.filter(|_| self.is_editable() && self.position > 0)
    }

    /// Identifies the step that [`undo`](Self::undo) takes back.
    pub fn last_step(&self) -> Option<u64> {
        self.undo_title().map(|_| self.state().id)
    }

    pub fn redo_title(&self) -> Option<&Title> {
        let next = self.steps.get(self.position + 1);
        next.filter(|_| self.is_editable())?.title.as_ref()
    }

    /// `false` if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let possible = self.undo_title().is_some();
        if possible {
            self.go_to(self.position - 1);
        }
        possible
    }

    pub fn redo(&mut self) -> bool {
        let possible = self.redo_title().is_some();
        if possible {
            self.go_to(self.position + 1);
        }
        possible
    }

    fn go_to(&mut self, position: usize) {
        self.position = position;
        self.last_edit = None;
        self.failure = None;
        self.due = Instant::now() + QUIET;
    }

    /// When [`poll`](Self::poll) will have something, unless anything changes.
    pub fn due(&self) -> Option<Instant> {
        let is_waiting = self.has_changes()
            && self.writing.is_none()
            && self.trouble.is_none()
            && self.failure.is_none();
        is_waiting.then_some(self.due)
    }

    /// What has to be written now. The result goes to [`written`](Self::written);
    /// until then there is nothing more, and nobody may call
    /// [`external`](Self::external).
    pub fn poll(&mut self, now: Instant) -> Option<Write> {
        if self.due()? > now {
            return None;
        }
        let target = self.state().clone();
        let task = match (&self.file.text, &target.text) {
            (Some(now), Some(then)) => Task::Restore {
                now: now.clone(),
                then: then.clone(),
            },
            _ => Task::Apply {
                before: Box::new(self.file.config.clone()),
                after: Box::new(target.config.clone()),
            },
        };
        self.writing = Some(target);
        Some(Write {
            task,
            backup: self.backup.clone(),
        })
    }

    /// For others who change the file on behalf of this window.
    pub fn backup(&self) -> SessionBackup {
        self.backup.clone()
    }

    pub fn written(&mut self, result: Result<Written, ApplyError>) {
        let Some(target) = self.writing.take() else {
            return;
        };
        match result {
            Ok(Written { before, after }) => {
                if self.file.text.as_ref().is_some_and(|text| *text != before) {
                    // Somebody has changed a comment. The older texts lack it.
                    self.forget_texts();
                }
                self.remember(self.file.id, &before);
                self.remember(target.id, &after);
                self.file = State {
                    text: Some(after),
                    ..target
                };
            }
            Err(ApplyError::Changed) => {
                // The steps stay for now: maybe only a comment is different. If it
                // is more, `external` ends them.
                self.forget_texts();
                self.trouble = Some(Trouble::Unread);
            }
            // What has been undone in the meantime need not be written.
            Err(error) if self.has_changes() => self.failure = Some(Failure::from(&error)),
            Err(_) => {}
        }
    }

    fn remember(&mut self, id: u64, text: &str) {
        if let Some(step) = self.steps.iter_mut().find(|step| step.state.id == id) {
            step.state.text = Some(text.to_owned());
        }
    }

    fn forget_texts(&mut self) {
        self.file.text = None;
        for step in &mut self.steps {
            step.state.text = None;
        }
    }

    /// Whether the file has to be read before anything can be written.
    pub fn is_unread(&self) -> bool {
        matches!(self.trouble, Some(Trouble::Unread))
    }

    /// The content of the file, read since the last own change.
    pub fn external(&mut self, content: Result<Config, ConfigError>) -> External {
        let config = match content {
            Ok(config) => config,
            Err(error) => {
                self.trouble = Some(Trouble::Broken(error.clone()));
                return External::Broken(error);
            }
        };
        self.trouble = None;
        // Whatever has prevented writing may be over.
        self.failure = None;
        if config == self.file.config {
            External::Same
        } else if self.has_changes() && config != *self.current() {
            self.trouble = Some(Trouble::Conflict(config));
            External::Conflict
        } else if !self.has_changes() && with_login(&self.file.config, &config) == config {
            self.take_login(config);
            External::NewLogin
        } else {
            self.begin(config);
            External::Reloaded
        }
    }

    /// Every step gets this login, as nobody would expect to undo that one here.
    fn take_login(&mut self, config: Config) {
        self.forget_texts();
        for step in &mut self.steps {
            step.state.config = with_login(&step.state.config, &config);
        }
        self.file.config = config;
        self.last_edit = None;
    }

    fn begin(&mut self, config: Config) {
        self.file = self.new_state(config);
        self.steps = vec![Step::new(None, self.file.clone())];
        self.position = 0;
        self.last_edit = None;
        self.failure = None;
    }

    /// Ends a conflict. An error says why my version is not possible; then the
    /// conflict goes on.
    pub fn resolve(&mut self, version: Version) -> Result<(), String> {
        let Some(Trouble::Conflict(file)) = &self.trouble else {
            return Ok(());
        };
        let file = file.clone();
        let mine = match version {
            Version::File => None,
            Version::Mine => Some(merge(&self.file.config, self.current(), &file)?),
        };
        let title = self.pending_title();
        self.begin(file);
        self.trouble = None;
        if let Some(mine) = mine.filter(|mine| *mine != self.file.config) {
            let state = self.new_state(mine);
            self.steps.push(Step::new(Some(title), state));
            self.position = 1;
            self.due = Instant::now();
        }
        Ok(())
    }

    /// Does not wait any longer, and tries again what has failed.
    pub fn hurry(&mut self) {
        self.failure = None;
        self.due = Instant::now();
    }

    /// It should have been read, but it is gone. `false` if there is nothing to write
    /// into a new one.
    pub fn lose(&mut self) -> bool {
        let has_content = !self.file.config.pages.is_empty();
        if has_content {
            self.trouble = None;
            self.failure = Some(Failure::Gone);
        }
        has_content
    }

    /// What a new file has to have: the last content, with its exact text if that is
    /// known. Whatever has changed since is written after that as always. The result
    /// goes to [`created`](Self::created).
    pub fn lost(&self) -> (Config, Option<String>) {
        (self.file.config.clone(), self.file.text.clone())
    }

    /// With the text of the new file.
    pub fn created(&mut self, result: Result<String, ApplyError>) {
        self.failure = None;
        match result {
            Ok(text) => {
                self.remember(self.file.id, &text);
                self.file.text = Some(text);
                // An older one may be all that is left of the comments.
                self.backup.made();
                self.due = Instant::now();
            }
            Err(ApplyError::Changed) => {
                self.forget_texts();
                self.trouble = Some(Trouble::Unread);
            }
            Err(error) => self.failure = Some(Failure::from(&error)),
        }
    }

    /// The backup has changed places with the file, so what the file had before
    /// this session is kept already.
    pub fn backup_restored(&mut self) {
        self.backup.made();
        self.trouble = Some(Trouble::Unread);
    }
}

/// A change of the file, to be made on any thread.
#[derive(Debug)]
pub struct Write {
    task: Task,
    backup: SessionBackup,
}

#[derive(Debug)]
enum Task {
    Apply {
        before: Box<Config>,
        after: Box<Config>,
    },
    Restore {
        now: String,
        then: String,
    },
}

/// The whole file before and after a change.
#[derive(Debug, PartialEq)]
pub struct Written {
    before: String,
    after: String,
}

impl Write {
    pub fn run(self, path: &Path) -> Result<Written, ApplyError> {
        let backup = self.backup.next();
        let written = match self.task {
            Task::Apply { before, after } => {
                let applied = config::apply(path, &before, &after, backup)?;
                Written {
                    before: applied.before,
                    after: applied.after,
                }
            }
            Task::Restore { now, then } => {
                config::restore(path, &now, &then, backup)?;
                Written {
                    before: now,
                    after: then,
                }
            }
        };
        if written.before != written.after {
            self.backup.made();
        }
        Ok(written)
    }
}

/// For somebody who sees the window and not the log.
pub fn explain(error: &ApplyError) -> String {
    let ApplyError::Io(cause) = error else {
        return error.to_string();
    };
    match cause.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            fl!("file-read-only")
        }
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            fl!("file-disk-full")
        }
        ErrorKind::NotFound => fl!("file-gone"),
        _ => error.to_string(),
    }
}

/// The same configuration with what the logins of `other` have entered.
fn with_login(config: &Config, other: &Config) -> Config {
    let mut config = config.clone();
    config.discord_client_id = other.discord_client_id.clone();
    let url = other.home.as_ref().and_then(|home| home.url.clone());
    if config.home.is_some() || url.is_some() {
        config.home.get_or_insert_default().url = url;
    }
    config
}

fn changed_field(before: &Config, after: &Config) -> Option<Field> {
    let mut fields = Vec::new();
    if before.pages.len() != after.pages.len() {
        return None;
    }
    for (index, (old, new)) in before.pages.iter().zip(&after.pages).enumerate() {
        if old.keys.len() != new.keys.len() {
            return None;
        }
        if old.name != new.name {
            fields.push(Field::PageName(index));
        }
        for (place, (old, new)) in old.keys.iter().zip(&new.keys).enumerate() {
            fields.extend(changed_parts(old, new).map(|part| part(index, place)));
        }
    }
    if before.discord_client_id != after.discord_client_id {
        fields.push(Field::DiscordId);
    }
    if before.home != after.home {
        let nothing = Home::default();
        let old = before.home.as_ref().unwrap_or(&nothing);
        let new = after.home.as_ref().unwrap_or(&nothing);
        if old.entities != new.entities {
            return None;
        }
        if old.url != new.url {
            fields.push(Field::HomeUrl);
        }
        let named = old.entities.iter();
        let renamed = named.filter(|id| old.names.get(*id) != new.names.get(*id));
        fields.extend(renamed.cloned().map(Field::HomeName));
    }
    match fields.len() {
        1 => fields.pop(),
        _ => None,
    }
}

fn changed_parts(old: &Key, new: &Key) -> impl Iterator<Item = fn(usize, usize) -> Field> {
    let part = |is_changed: bool, field: fn(usize, usize) -> Field| is_changed.then_some(field);
    [
        part(old.label != new.label, Field::Label),
        part(old.icon != new.icon, Field::Icon),
        part(old.hold != new.hold, Field::Hold),
        part(old.action != new.action, Field::Action),
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;
    use crate::config::parse;
    use crate::i18n::{Language, speak};

    const TEXT: &str = "\
# Kopf
[[page]]
name = \"A\"

# Zur ersten Taste
[[page.key]]
label = \"eins\"
icon = \"1\"
action = { type = \"hide-deck\" }

[[page.key]]
label = \"zwei\"
icon = \"2\"
action = { type = \"hide-deck\" }

[[page]]
name = \"B\"
";

    /// Any name will do.
    fn deleted() -> Title {
        Title::KeyDeleted("eins".into())
    }

    struct Setup {
        _directory: TempDir,
        path: PathBuf,
        store: Store,
        now: Instant,
    }

    impl Setup {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("config.toml");
            fs::write(&path, TEXT).unwrap();
            Self {
                _directory: directory,
                path,
                store: Store::new(parse(TEXT)),
                now: Instant::now(),
            }
        }

        fn text(&self) -> String {
            fs::read_to_string(&self.path).unwrap()
        }

        fn backup(&self) -> Option<String> {
            fs::read_to_string(self.path.with_extension("toml.bak")).ok()
        }

        fn wait(&mut self, milliseconds: u64) {
            self.now += Duration::from_millis(milliseconds);
        }

        fn change(&mut self, title: Title, change: impl FnOnce(&mut Config)) {
            self.store.change_at(self.now, title, change).unwrap();
        }

        /// A step of its own, whatever has been before.
        fn rename(&mut self, name: &str) {
            self.wait(1001);
            self.label(name);
        }

        fn label(&mut self, name: &str) {
            self.change(Title::KeyRenamed, |config| {
                config.pages[0].keys[0].label = name.into();
            });
        }

        fn delete(&mut self) {
            self.change(deleted(), |config| {
                config.pages[0].keys.remove(0);
            });
        }

        fn first(&self) -> &str {
            &self.store.current().pages[0].keys[0].label
        }

        /// Writes what has to be written, whenever that would be.
        fn write(&mut self) {
            self.wait(1000);
            let later = Instant::now().max(self.now) + QUIET;
            let write = self.store.poll(later).expect("something to write");
            let result = write.run(&self.path);
            self.store.written(result);
        }

        fn write_all(&mut self) {
            self.write();
            assert!(self.store.is_saved(), "{:?}", self.store.problem());
            assert_eq!(parse(&self.text()).as_ref(), Ok(self.store.current()));
        }

        fn read(&mut self) -> External {
            self.store.external(parse(&self.text()))
        }

        /// Another program changes the file.
        fn replace(&self, old: &str, new: &str) {
            let text = self.text();
            assert!(text.contains(old), "{text}");
            fs::write(&self.path, text.replacen(old, new, 1)).unwrap();
        }
    }

    #[test]
    fn writing_waits_for_300_ms_of_silence() {
        let mut setup = Setup::new();
        assert!(setup.store.is_saved());
        assert_eq!(setup.store.due(), None);
        let start = setup.now;
        let at = |ms| start + Duration::from_millis(ms);
        setup.label("a");
        setup.wait(200);
        setup.label("ab");
        assert!(!setup.store.is_saved());
        assert_eq!(setup.store.due(), Some(at(500)));
        assert!(setup.store.poll(at(499)).is_none());
        let write = setup.store.poll(at(500)).unwrap();
        // One at a time.
        assert!(setup.store.poll(at(5000)).is_none());
        setup.wait(400);
        setup.label("abc");
        assert_eq!(setup.store.due(), None);
        setup.store.written(write.run(&setup.path));
        assert!(!setup.store.is_saved());
        assert!(setup.text().contains("\"ab\""));
        assert_eq!(setup.store.due(), Some(at(900)));
        setup.write_all();
        assert!(setup.text().contains("\"abc\""));
        assert_eq!(setup.store.due(), None);
    }

    #[test]
    fn typing_in_one_field_is_one_step() {
        let mut setup = Setup::new();
        for name in ["C", "Ch", "Chr"] {
            setup.label(name);
            // Being written in between makes no difference.
            setup.write_all();
        }
        assert_eq!(setup.store.undo_title(), Some(&Title::KeyRenamed));
        assert!(setup.store.undo());
        assert_eq!(setup.first(), "eins");
        assert_eq!(setup.store.undo_title(), None);
        assert!(!setup.store.undo());
        assert_eq!(setup.store.redo_title(), Some(&Title::KeyRenamed));
        assert!(setup.store.redo());
        assert_eq!(setup.first(), "Chr");
        assert!(!setup.store.redo());
        // After that a new one begins.
        setup.label("Chro");
        setup.store.undo();
        assert_eq!(setup.first(), "Chr");
    }

    #[test]
    fn pauses_other_fields_and_other_titles_begin_a_new_step() {
        let mut setup = Setup::new();
        setup.label("a");
        setup.wait(1000);
        setup.label("ab");
        setup.wait(1001);
        setup.label("abc");
        setup.change(Title::KeyRenamed, |config| {
            config.pages[0].keys[1].label = "x".into();
        });
        setup.change(Title::KeyIcon("x".into()), |config| {
            config.pages[0].keys[1].icon = "x".into();
        });
        setup.change(Title::KeyChanged("x".into()), |config| {
            config.pages[0].keys[1].icon = "y".into();
        });
        // Not a single field, so never the same.
        setup.delete();
        setup.delete();
        let mut titles = Vec::new();
        while let Some(title) = setup.store.undo_title() {
            titles.push(title.clone());
            setup.store.undo();
        }
        let (chosen, icon) = (Title::KeyChanged("x".into()), Title::KeyIcon("x".into()));
        assert_eq!(titles[..4], [deleted(), deleted(), chosen, icon]);
        assert_eq!(titles[4..], [const { Title::KeyRenamed }; 3]);
        setup.store.redo();
        assert_eq!(setup.first(), "ab");
    }

    /// What is one step does not depend on how it is called.
    #[test]
    fn steps_are_told_apart_in_every_language_alike() {
        let mut setup = Setup::new();
        for (language, name) in [(Language::En, "a"), (Language::De, "ab")] {
            let _language = speak(language);
            setup.label(name);
        }
        let key = |config: &mut Config, hold| config.pages[0].keys[0].hold = hold;
        // The same field at once, but there and back.
        setup.change(Title::KeyHold, |config| key(config, true));
        setup.change(Title::KeyTap, |config| key(config, false));
        for title in [Title::KeyTap, Title::KeyHold, Title::KeyRenamed] {
            assert_eq!(setup.store.undo_title(), Some(&title));
            setup.store.undo();
        }
        assert_eq!(setup.store.undo_title(), None);
    }

    #[test]
    fn typing_back_and_forth_is_no_step_at_all() {
        let mut setup = Setup::new();
        setup.label("einsx");
        setup.label("eins");
        assert_eq!(setup.store.undo_title(), None);
        assert!(setup.store.is_saved());
        // Even if it has been written already.
        setup.label("einsx");
        setup.write_all();
        setup.label("eins");
        assert_eq!(setup.store.undo_title(), None);
        setup.write_all();
        assert_eq!(setup.text(), TEXT);
        // The same once more changes nothing, not even what can be redone.
        setup.rename("neu");
        setup.store.undo();
        setup.label("eins");
        assert_eq!(setup.store.redo_title(), Some(&Title::KeyRenamed));
        setup.label("anders");
        assert_eq!(setup.store.redo_title(), None);
    }

    #[test]
    fn undo_goes_back_across_pages_to_the_exact_text() {
        let mut setup = Setup::new();
        setup.delete();
        setup.write_all();
        let without = setup.text();
        assert!(!without.contains("Zur ersten Taste"));
        setup.change(Title::PageRenamed, |config| {
            config.pages[1].name = "Neu".into();
        });
        setup.write_all();
        let renamed = setup.text();
        setup.change(Title::PageDeleted("A".into()), |config| {
            config.pages.remove(0);
        });
        setup.write_all();
        let last = setup.text();

        for expected in [&renamed, &without, TEXT] {
            assert!(setup.store.undo());
            setup.write_all();
            assert_eq!(setup.text(), expected);
        }
        for expected in [&without, &renamed, &last] {
            assert!(setup.store.redo());
            setup.write_all();
            assert_eq!(setup.text(), *expected);
        }
        // All of them at once.
        while setup.store.undo() {}
        setup.write_all();
        assert_eq!(setup.text(), TEXT);
    }

    #[test]
    fn a_step_that_is_not_written_is_undone_in_memory() {
        let mut setup = Setup::new();
        setup.delete();
        setup.store.undo();
        assert!(setup.store.is_saved());
        assert_eq!(setup.store.due(), None);
        // The one in between has never been in the file.
        setup.delete();
        setup.rename("neu");
        setup.write_all();
        setup.store.undo();
        setup.write_all();
        assert_eq!(setup.first(), "zwei");
        setup.store.undo();
        setup.write_all();
        assert_eq!(setup.text(), TEXT);
    }

    #[test]
    fn undo_during_a_write_is_written_afterwards() {
        let mut setup = Setup::new();
        setup.delete();
        let write = setup.store.poll(setup.now + QUIET).unwrap();
        setup.store.undo();
        assert!(!setup.store.is_saved());
        setup.store.written(write.run(&setup.path));
        assert!(!setup.store.is_saved());
        setup.write_all();
        assert_eq!(setup.text(), TEXT);
    }

    #[test]
    fn there_are_at_most_200_steps() {
        let mut setup = Setup::new();
        for number in 0..=MAX_STEPS {
            setup.rename(&number.to_string());
        }
        setup.write_all();
        let mut count = 0;
        while setup.store.undo() {
            count += 1;
        }
        assert_eq!(count, 200);
        assert_eq!(setup.first(), "0");
        setup.write_all();
    }

    #[test]
    fn only_the_first_write_makes_a_backup() {
        let mut setup = Setup::new();
        setup.label("a");
        assert_eq!(setup.backup(), None);
        setup.write_all();
        assert_eq!(setup.backup().as_deref(), Some(TEXT));
        setup.rename("b");
        setup.write_all();
        setup.store.undo();
        setup.write_all();
        assert_eq!(setup.backup().as_deref(), Some(TEXT));
    }

    #[test]
    fn a_login_and_the_window_share_one_backup() {
        const URL: &str = "http://neu:8123";
        let login = |setup: &Setup, url| {
            config::set_home_url(&setup.path, url, Some(&setup.store.backup())).unwrap();
        };
        // The login comes first.
        let mut setup = Setup::new();
        login(&setup, URL);
        assert_eq!(setup.backup().as_deref(), Some(TEXT));
        assert_eq!(setup.read(), External::NewLogin);
        setup.rename("neu");
        setup.write_all();
        assert_eq!(setup.backup().as_deref(), Some(TEXT));
        // The window does.
        let mut setup = Setup::new();
        setup.rename("neu");
        setup.write_all();
        login(&setup, URL);
        assert_eq!(setup.backup().as_deref(), Some(TEXT));
        // One that changes nothing keeps nothing, and the first one that does so.
        let mut setup = Setup::new();
        config::set_home_url(&setup.path, URL, None).unwrap();
        assert_eq!(setup.backup(), None);
        let before = setup.text();
        setup.read();
        login(&setup, URL);
        assert_eq!(setup.backup(), None);
        setup.rename("neu");
        setup.write_all();
        assert_eq!(setup.backup(), Some(before));
    }

    #[test]
    fn invalid_changes_are_refused() {
        let _german = speak(Language::De);
        let mut setup = Setup::new();
        setup.rename("neu");
        setup.store.undo();
        let error = setup.store.change(Title::Several, |config| {
            config.pages.clear();
        });
        assert!(error.unwrap_err().reason.contains("keine Seite"));
        assert_eq!(setup.first(), "eins");
        assert!(setup.store.is_saved());
        assert!(setup.store.redo_title().is_some());
    }

    #[test]
    fn a_change_from_outside_is_taken_over() {
        let mut setup = Setup::new();
        assert_eq!(setup.read(), External::Same);
        setup.rename("neu");
        setup.write_all();
        assert_eq!(setup.read(), External::Same);
        assert!(setup.store.undo_title().is_some());

        setup.replace("neu", "außen");
        assert_eq!(setup.read(), External::Reloaded);
        assert_eq!(setup.first(), "außen");
        assert!(setup.store.is_saved());
        assert_eq!(setup.store.undo_title(), None);
        // From here on as before.
        setup.rename("weiter");
        setup.write_all();
        setup.store.undo();
        setup.write_all();
        assert_eq!(setup.first(), "außen");
    }

    #[test]
    fn the_steps_survive_a_login() {
        const URL: &str = "http://neu:8123";
        let added = || Title::DeviceAdded("light.a".into());
        let mut setup = Setup::new();
        setup.rename("neu");
        setup.write_all();
        setup.change(added(), |config| {
            let home = config.home.get_or_insert_default();
            home.entities.push("light.a".into());
        });
        setup.write_all();
        setup.delete();
        setup.store.undo();
        let step = setup.store.last_step();
        config::set_home_url(&setup.path, URL, None).unwrap();
        config::set_discord_client_id(&setup.path, "42", None).unwrap();
        assert_eq!(setup.read(), External::NewLogin);
        assert!(setup.store.is_saved());
        assert_eq!(setup.store.last_step(), step);
        assert_eq!(setup.store.redo_title(), Some(&deleted()));
        assert_eq!(setup.store.undo_title(), Some(&added()));
        while setup.store.undo() {
            setup.write_all();
            // Nobody has asked to sign out.
            let config = setup.store.current();
            assert_eq!(config.discord_client_id.as_deref(), Some("42"));
            assert_eq!(config.home.as_ref().unwrap().url.as_deref(), Some(URL));
        }
        assert_eq!(setup.first(), "eins");
        let home = setup.store.current().home.as_ref();
        assert!(home.unwrap().entities.is_empty());
        while setup.store.redo() {
            setup.write_all();
        }
        assert_eq!(setup.first(), "zwei");

        // Together with anything else it is a file like any other.
        config::set_home_url(&setup.path, "http://ha", None).unwrap();
        setup.replace("\"B\"", "\"außen\"");
        assert_eq!(setup.read(), External::Reloaded);
        assert_eq!(setup.store.undo_title(), None);
    }

    #[test]
    fn a_change_from_outside_does_not_overwrite_an_open_one() {
        for (version, first, second) in [
            (Version::Mine, "meins", "außen"),
            (Version::File, "eins", "außen"),
        ] {
            let mut setup = Setup::new();
            setup.rename("meins");
            setup.replace("zwei", "außen");
            assert_eq!(setup.read(), External::Conflict);
            assert_eq!(setup.store.problem(), Some(Problem::Conflict));
            assert_eq!(setup.first(), "meins");
            // Until the user has decided, nothing happens.
            assert_eq!(setup.store.due(), None);
            assert!(!setup.store.is_editable());
            assert!(
                setup
                    .store
                    .change(Title::Several, |config| config.pages.clear())
                    .is_err()
            );
            assert!(!setup.store.undo());
            assert!(!setup.store.is_saved());

            setup.store.resolve(version).unwrap();
            assert_eq!(setup.store.problem(), None);
            if version == Version::Mine {
                assert!(setup.store.due().unwrap() <= Instant::now());
                assert_eq!(setup.store.undo_title(), Some(&Title::KeyRenamed));
                setup.write_all();
            }
            assert!(setup.store.is_saved());
            assert_eq!(setup.first(), first);
            assert_eq!(setup.store.current().pages[0].keys[1].label, second);
            // Back to what the file had, not to what the window had.
            setup.store.undo();
            assert_eq!(setup.first(), "eins");
            assert_eq!(setup.store.current().pages[0].keys[1].label, second);
            assert_eq!(setup.store.undo_title(), None);
        }
    }

    #[test]
    fn a_version_that_does_not_fit_is_explained() {
        let _german = speak(Language::De);
        let mut setup = Setup::new();
        setup.rename("meins");
        let gone = TEXT.replace(
            "[[page.key]]\nlabel = \"eins\"\nicon = \"1\"\naction = { type = \"hide-deck\" }\n",
            "",
        );
        fs::write(&setup.path, &gone).unwrap();
        assert_eq!(setup.read(), External::Conflict);
        let reason = setup.store.resolve(Version::Mine).unwrap_err();
        assert!(reason.contains("„meins“"), "{reason}");
        assert_eq!(setup.store.problem(), Some(Problem::Conflict));
        assert_eq!(setup.first(), "meins");
        setup.store.resolve(Version::File).unwrap();
        assert_eq!(setup.first(), "zwei");
        assert_eq!(setup.text(), gone);
    }

    #[test]
    fn a_conflict_ends_if_the_file_changes_back_or_likewise() {
        let mut setup = Setup::new();
        setup.rename("meins");
        setup.replace("eins", "außen");
        assert_eq!(setup.read(), External::Conflict);
        fs::write(&setup.path, TEXT).unwrap();
        assert_eq!(setup.read(), External::Same);
        assert!(!setup.store.is_saved());
        setup.replace("eins", "meins");
        assert_eq!(setup.read(), External::Reloaded);
        assert!(setup.store.is_saved());
        assert_eq!(setup.first(), "meins");
    }

    #[test]
    fn a_broken_file_stops_everything_until_it_is_valid() {
        let mut setup = Setup::new();
        setup.rename("meins");
        setup.replace("[[page]]\nname = \"B\"", "[[page]\nname = \"B\"");
        let External::Broken(error) = setup.read() else {
            panic!("not broken");
        };
        assert_eq!(error.line, Some(16));
        assert_eq!(setup.store.problem(), Some(Problem::Broken(&error)));
        assert!(!setup.store.is_editable());
        assert_eq!(setup.store.due(), None);
        assert!(!setup.store.undo());
        assert!(setup.store.change(Title::Several, |_| ()).is_err());

        // The open change has waited.
        fs::write(&setup.path, TEXT).unwrap();
        assert_eq!(setup.read(), External::Same);
        assert!(setup.store.is_editable());
        assert_eq!(setup.first(), "meins");
        setup.write_all();
    }

    #[test]
    fn a_file_that_is_broken_from_the_start_can_become_valid() {
        let mut setup = Setup::new();
        fs::write(&setup.path, "[[page]").unwrap();
        setup.store = Store::new(parse("[[page]"));
        assert!(!setup.store.is_editable());
        assert!(setup.store.is_saved());
        fs::write(&setup.path, TEXT).unwrap();
        assert_eq!(setup.read(), External::Reloaded);
        assert_eq!(setup.first(), "eins");
        setup.rename("neu");
        setup.write_all();
    }

    #[test]
    fn my_version_has_a_title_of_its_own_unless_it_is_one_step() {
        const OWN: Option<Title> = Some(Title::Several);
        type Prepare = fn(&mut Setup);
        let cases: [(Prepare, Option<Title>); 9] = [
            // A new branch behind the file: the file comes from a step that is gone.
            (
                |setup| {
                    setup.rename("x");
                    setup.write_all();
                    setup.store.undo();
                    setup.delete();
                },
                OWN,
            ),
            // The same without undo, as the step has come to nothing.
            (
                |setup| {
                    setup.label("x");
                    setup.write_all();
                    setup.label("eins");
                    setup.delete();
                },
                OWN,
            ),
            // The branch itself is in the file.
            (
                |setup| {
                    setup.rename("x");
                    setup.write_all();
                    setup.store.undo();
                    setup.delete();
                    setup.write_all();
                    setup.rename("y");
                },
                Some(Title::KeyRenamed),
            ),
            (|setup| setup.rename("x"), Some(Title::KeyRenamed)),
            // Goes on after it has been written.
            (
                |setup| {
                    setup.label("x");
                    setup.write_all();
                    setup.label("xy");
                },
                Some(Title::KeyRenamed),
            ),
            // Two of them are more than the last one says.
            (
                |setup| {
                    setup.rename("x");
                    setup.delete();
                },
                OWN,
            ),
            // Back to the start, which has no title.
            (
                |setup| {
                    setup.rename("x");
                    setup.write_all();
                    setup.store.undo();
                },
                OWN,
            ),
            // Back to a step that is not the one undone.
            (
                |setup| {
                    setup.rename("x");
                    setup.write_all();
                    setup.delete();
                    setup.write_all();
                    setup.store.undo();
                },
                OWN,
            ),
            (
                |setup| {
                    setup.rename("x");
                    setup.write_all();
                    setup.store.undo();
                    setup.write_all();
                    setup.store.redo();
                },
                Some(Title::KeyRenamed),
            ),
        ];
        for (index, (prepare, title)) in cases.into_iter().enumerate() {
            // The file has changed, and the user wants both.
            let mut setup = Setup::new();
            prepare(&mut setup);
            setup.replace("\"B\"", "\"außen\"");
            assert_eq!(setup.read(), External::Conflict);
            setup.store.resolve(Version::Mine).unwrap();
            let after_conflict = setup.store.undo_title().cloned();

            // Only a comment has, but the text to go back to does not fit.
            let mut setup = Setup::new();
            prepare(&mut setup);
            let write = setup.store.poll(Instant::now().max(setup.now) + QUIET);
            assert!(write.is_some());
            let before = setup.store.undo_title().cloned();
            setup.store.written(Err(ApplyError::Changed));
            assert_eq!(setup.read(), External::Same);
            assert_eq!(setup.store.undo_title(), before.as_ref(), "{index}");
            // It is the same after a conflict.
            setup.replace("\"B\"", "\"außen\"");
            assert_eq!(setup.read(), External::Conflict);
            setup.store.resolve(Version::Mine).unwrap();
            let titles = [after_conflict.as_ref(), setup.store.undo_title()];
            assert_eq!(titles, [title.as_ref(); 2], "{index}");
        }
    }

    #[test]
    fn a_state_that_was_older_than_the_file_counts_as_new_afterwards() {
        let mut setup = Setup::new();
        setup.rename("x");
        setup.write_all();
        setup.delete();
        setup.write_all();
        setup.store.undo();
        assert!(setup.store.poll(Instant::now() + QUIET).is_some());
        setup.store.written(Err(ApplyError::Changed));
        assert_eq!(setup.read(), External::Same);
        setup.write_all();
        setup.rename("y");
        setup.write_all();
        setup.store.undo();
        setup.store.undo();
        setup.write_all();
        setup.store.redo();
        setup.store.redo();
        setup.replace("\"B\"", "\"außen\"");
        assert_eq!(setup.read(), External::Conflict);
        setup.store.resolve(Version::Mine).unwrap();
        // Two steps, not only the last one.
        assert_eq!(setup.store.undo_title(), Some(&Title::Several));
    }

    #[test]
    fn the_last_step_is_recognized_as_long_as_it_can_be_undone() {
        let mut setup = Setup::new();
        assert_eq!(setup.store.last_step(), None);
        setup.delete();
        let deleted = setup.store.last_step();
        assert!(deleted.is_some());
        // Being written does not make it another one.
        setup.write_all();
        assert_eq!(setup.store.last_step(), deleted);
        setup.rename("neu");
        assert_ne!(setup.store.last_step(), deleted);
        setup.store.undo();
        assert_eq!(setup.store.last_step(), deleted);
        // Nothing can be undone during a conflict or without a valid file.
        setup.rename("neu");
        setup.replace("zwei", "außen");
        setup.read();
        assert_eq!(setup.store.last_step(), None);
        setup.store.external(parse("[[page]"));
        assert_eq!(setup.store.last_step(), None);
    }

    #[test]
    fn a_failed_write_of_something_undone_is_no_problem() {
        let mut setup = Setup::new();
        setup.rename("neu");
        assert!(setup.store.poll(setup.now + QUIET).is_some());
        setup.store.undo();
        let full = io::Error::other("voll");
        setup.store.written(Err(ApplyError::Io(full)));
        assert!(setup.store.is_saved());
        assert_eq!(setup.store.problem(), None);
        assert_eq!(setup.text(), TEXT);
        // But redoing it is written.
        setup.store.redo();
        setup.write_all();
    }

    #[test]
    fn a_failed_write_keeps_the_change() {
        let mut setup = Setup::new();
        setup.rename("neu");
        assert!(setup.store.poll(setup.now + QUIET).is_some());
        let full = io::Error::other("voll");
        setup.store.written(Err(ApplyError::Io(full)));
        let Some(Problem::NotWritten(reason)) = setup.store.problem() else {
            panic!("no problem");
        };
        assert!(reason.contains("voll"), "{reason}");
        assert_eq!(setup.first(), "neu");
        assert!(!setup.store.is_saved());
        // Not again and again.
        assert_eq!(setup.store.due(), None);
        setup.store.hurry();
        assert!(setup.store.due().unwrap() <= Instant::now());
        setup.write_all();

        setup.rename("noch einer");
        assert!(setup.store.poll(setup.now + QUIET).is_some());
        let full = io::Error::other("voll");
        setup.store.written(Err(ApplyError::Io(full)));
        // So does whatever happens to the file.
        assert_eq!(setup.read(), External::Same);
        assert_eq!(setup.store.problem(), None);
        assert!(setup.store.due().is_some());
        assert!(setup.store.poll(setup.now + QUIET).is_some());
        let full = io::Error::other("voll");
        setup.store.written(Err(ApplyError::Io(full)));
        // The next change tries it as well.
        setup.rename("anders");
        assert_eq!(setup.store.problem(), None);
        setup.write_all();
        assert_eq!(setup.backup().as_deref(), Some(TEXT));
    }

    #[test]
    fn comments_from_outside_survive_undo() {
        let mut setup = Setup::new();
        setup.rename("neu");
        setup.write_all();
        // The configuration stays the same, so the window hears nothing of it.
        setup.replace("# Kopf", "# Kopf, von außen");
        assert_eq!(setup.read(), External::Same);
        setup.change(Title::PageRenamed, |config| {
            config.pages[1].name = "Neu".into();
        });
        setup.write_all();
        while setup.store.undo() {
            setup.write_all();
        }
        assert_eq!(setup.text(), TEXT.replace("# Kopf", "# Kopf, von außen"));
    }

    #[test]
    fn undo_in_a_text_that_somebody_has_changed_keeps_both() {
        let mut setup = Setup::new();
        setup.rename("neu");
        setup.write_all();
        setup.replace("# Kopf", "# Kopf, von außen");
        setup.store.undo();
        setup.write();
        // The text to go back to does not fit any more.
        assert!(setup.store.is_unread());
        assert_eq!(setup.store.due(), None);
        assert_eq!(setup.read(), External::Same);
        setup.write_all();
        assert_eq!(setup.text(), TEXT.replace("# Kopf", "# Kopf, von außen"));
        assert!(setup.store.redo());
        setup.write_all();
        assert_eq!(setup.first(), "neu");
    }

    #[test]
    fn an_unnoticed_change_from_outside_leads_to_a_conflict() {
        let mut setup = Setup::new();
        setup.rename("meins");
        setup.replace("zwei", "außen");
        setup.write();
        assert!(setup.store.is_unread());
        assert_eq!(setup.read(), External::Conflict);
        assert!(setup.text().contains("außen"));
        setup.store.resolve(Version::Mine).unwrap();
        setup.write_all();
        assert!(setup.text().contains("außen"));
        assert!(setup.text().contains("meins"));
    }

    #[test]
    fn a_restored_backup_is_not_overwritten_by_the_next_change() {
        let mut setup = Setup::new();
        fs::write(&setup.path, "[[page]").unwrap();
        fs::write(setup.path.with_extension("toml.bak"), TEXT).unwrap();
        setup.store = Store::new(parse("[[page]"));
        config::restore_backup(&setup.path).unwrap();
        setup.store.backup_restored();
        assert!(setup.store.is_unread());
        assert_eq!(setup.read(), External::Reloaded);
        setup.rename("neu");
        setup.write_all();
        assert_eq!(setup.backup().as_deref(), Some("[[page]"));
    }
}
