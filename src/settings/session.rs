//! Keeps the store and the file in step. Belongs to the main loop, but reads and
//! writes on other threads, one thing at a time. So what has been read is never
//! older than the last own write.

use std::cell::{Cell, Ref, RefCell};
use std::panic;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::{gio, glib};

use super::store::{External, Problem, Store, Version, explain};
use super::title::Title;
use crate::config::{self, ApplyError, Config, ConfigError};
use crate::fl;

/// How long closing the window waits for the file.
const PATIENCE: Duration = Duration::from_secs(2);

/// What has just happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The user has changed something.
    Edited,
    /// Undo, redo, or one version of two: the configuration is another one.
    Replaced,
    /// It is another one because the file has changed.
    Reloaded,
    /// The same, but only a login is different. The steps are still there.
    NewLogin,
    /// The same configuration, but something else about it may be different.
    Status,
    /// It is another one because the backup is the file now.
    BackupRestored,
    /// With the reason.
    BackupFailed(String),
}

type Listener = Rc<dyn Fn(Update)>;

pub struct Session {
    path: PathBuf,
    store: RefCell<Store>,
    is_busy: Cell<bool>,
    wants_reading: Cell<bool>,
    wants_backup: Cell<bool>,
    wants_file: Cell<bool>,
    has_backup: Cell<bool>,
    /// The backup is the file now, but nobody has read it yet.
    is_restored: Cell<bool>,
    /// The backup was not used because the file had changed.
    is_refused: Cell<bool>,
    timer: RefCell<Option<glib::JoinHandle<()>>>,
    listener: RefCell<Option<Listener>>,
}

impl Session {
    pub fn new(path: PathBuf, config: Result<Config, ConfigError>) -> Rc<Self> {
        let has_backup = config.is_err() && config::has_backup(&path);
        Rc::new(Self {
            path,
            store: RefCell::new(Store::new(config)),
            is_busy: Cell::new(false),
            wants_reading: Cell::new(false),
            wants_backup: Cell::new(false),
            wants_file: Cell::new(false),
            has_backup: Cell::new(has_backup),
            is_restored: Cell::new(false),
            is_refused: Cell::new(false),
            timer: RefCell::default(),
            listener: RefCell::default(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn store(&self) -> Ref<'_, Store> {
        self.store.borrow()
    }

    /// Whether a broken file could be replaced by its backup.
    pub fn has_backup(&self) -> bool {
        self.has_backup.get()
    }

    /// Calls back after everything that happens, instead of any earlier listener.
    pub fn listen(&self, listener: impl Fn(Update) + 'static) {
        self.listener.replace(Some(Rc::new(listener)));
    }

    pub fn tell(&self, update: Update) {
        let listener = self.listener.borrow().clone();
        if let Some(listener) = listener {
            listener(update);
        }
    }

    /// See [`Store::change`].
    pub fn change(
        self: &Rc<Self>,
        title: Title,
        change: impl FnOnce(&mut Config),
    ) -> Result<(), ConfigError> {
        let before = self.store().revision();
        self.store.borrow_mut().change(title, change)?;
        if self.store().revision() != before {
            self.tell(Update::Edited);
            self.work();
        }
        Ok(())
    }

    pub fn undo(self: &Rc<Self>) {
        let is_other = self.store.borrow_mut().undo();
        self.replaced(is_other);
    }

    pub fn redo(self: &Rc<Self>) {
        let is_other = self.store.borrow_mut().redo();
        self.replaced(is_other);
    }

    fn replaced(self: &Rc<Self>, is_other: bool) {
        if is_other {
            self.tell(Update::Replaced);
            self.work();
        }
    }

    /// See [`Store::resolve`].
    pub fn resolve(self: &Rc<Self>, version: Version) -> Result<(), String> {
        self.store.borrow_mut().resolve(version)?;
        self.replaced(true);
        Ok(())
    }

    /// Tries again what has failed.
    pub fn retry(self: &Rc<Self>) {
        self.store.borrow_mut().hurry();
        self.tell(Update::Status);
        self.work();
    }

    /// Something has happened to the file.
    pub fn read_again(self: &Rc<Self>) {
        self.wants_reading.set(true);
        self.work();
    }

    pub fn restore_backup(self: &Rc<Self>) {
        self.wants_backup.set(true);
        self.work();
    }

    /// Writes the file once more after it has been deleted.
    pub fn create_file(self: &Rc<Self>) {
        self.wants_file.set(true);
        self.work();
    }

    /// Writes what is not written yet, without the usual pause. An error says why
    /// it is not in the file.
    pub async fn finish(self: &Rc<Self>) -> Result<(), String> {
        let end = Instant::now() + PATIENCE;
        self.retry();
        loop {
            {
                let store = self.store();
                if store.is_saved() {
                    return Ok(());
                }
                match store.problem() {
                    Some(problem) if !self.is_busy.get() => return Err(problem.to_string()),
                    _ if Instant::now() >= end => {
                        return Err(fl!("file-slow"));
                    }
                    _ => {}
                }
            }
            glib::timeout_future(Duration::from_millis(10)).await;
        }
    }

    /// Does the next thing that is to be done.
    fn work(self: &Rc<Self>) {
        if self.is_busy.get() {
            return;
        }
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
        let path = self.path.clone();
        if self.wants_backup.take() {
            return self.start(
                move || config::restore_backup(&path),
                |session, result| match result {
                    Ok(_) => {
                        session.store.borrow_mut().backup_restored();
                        session.is_restored.set(true);
                    }
                    Err(ApplyError::Changed) => session.backup_refused(),
                    Err(error) => {
                        let reason = error.to_string();
                        tracing::warn!("{}", fl!("file-not-restored", error = reason));
                        session.tell(Update::BackupFailed(explain(&error)));
                    }
                },
            );
        }
        if self.wants_file.take() {
            let (config, text) = self.store().lost();
            return self.start(
                move || config::create(&path, &config, text.as_deref()),
                |session, result| {
                    if let Err(error) = &result {
                        let error = error.to_string();
                        tracing::warn!("{}", fl!("file-not-created", error = error));
                    }
                    session.store.borrow_mut().created(result);
                    session.tell(Update::Status);
                },
            );
        }
        if self.wants_reading.take() || self.store().is_unread() {
            return self.start(
                move || {
                    let content = config::read(&path);
                    let is_broken = matches!(content, Some(Err(_)));
                    (content, is_broken && config::has_backup(&path))
                },
                |session, (content, has_backup)| session.show(content, has_backup),
            );
        }
        let now = Instant::now();
        let write = self.store.borrow_mut().poll(now);
        if let Some(write) = write {
            return self.start(
                move || write.run(&path),
                |session, result| {
                    if let Err(error) = &result {
                        let error = error.to_string();
                        tracing::warn!("{}", fl!("file-not-written", error = error));
                    }
                    session.store.borrow_mut().written(result);
                    session.tell(Update::Status);
                },
            );
        }
        let due = self.store().due();
        if let Some(due) = due {
            let session = self.clone();
            let timer = glib::spawn_future_local(async move {
                glib::timeout_future(due - now).await;
                // Nobody has to stop it any more.
                session.timer.take();
                session.work();
            });
            self.timer.replace(Some(timer));
        }
    }

    /// What is in the file now says whether it is still needed.
    fn backup_refused(&self) {
        self.is_refused.set(true);
        self.wants_reading.set(true);
    }

    fn start<T: Send + 'static>(
        self: &Rc<Self>,
        task: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        self.is_busy.set(true);
        let session = self.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(task).await;
            session.is_busy.set(false);
            done(
                &session,
                result.unwrap_or_else(|panic| panic::resume_unwind(panic)),
            );
            session.work();
        });
    }

    fn show(&self, content: Option<Result<Config, ConfigError>>, has_backup: bool) {
        let is_refused = self.is_refused.take();
        let content = match content {
            Some(content) => content,
            // It has to be there for the next write.
            None if self.store().is_unread()
                && !self.is_restored.get()
                && self.store.borrow_mut().lose() =>
            {
                self.tell(Update::Status);
                return;
            }
            None if self.store().is_unread() => Err(ConfigError {
                line: None,
                reason: fl!("file-gone"),
            }),
            // An editor is about to replace it, but whoever has asked for the backup
            // gets an answer.
            None if is_refused => {
                self.tell(Update::BackupFailed(fl!("file-gone-now")));
                return;
            }
            None => return,
        };
        self.has_backup.set(has_backup);
        let external = self.store.borrow_mut().external(content);
        let is_restored = self.is_restored.take();
        self.tell(match external {
            External::Same | External::Reloaded | External::NewLogin if is_restored => {
                Update::BackupRestored
            }
            External::Reloaded => Update::Reloaded,
            External::NewLogin => Update::NewLogin,
            External::Broken(_) if is_refused => Update::BackupFailed(fl!("file-still-broken")),
            External::Same | External::Conflict | External::Broken(_) => Update::Status,
        });
    }
}

impl std::fmt::Display for Problem<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Broken(error) => f.write_str(&fl!("file-broken", error = error.to_string())),
            Self::Conflict => f.write_str(&fl!("file-undecided")),
            Self::Gone => f.write_str(&fl!("file-gone")),
            Self::NotWritten(reason) => f.write_str(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    use tempfile::TempDir;

    use super::*;
    use crate::config::{default_text, parse};
    use crate::i18n::{Language, speak};

    /// In English, like everything that happens on a thread of its own.
    const DEFAULT: &str = default_text(Language::En);

    struct Setup {
        _directory: TempDir,
        path: PathBuf,
        session: Rc<Session>,
        updates: Rc<RefCell<Vec<Update>>>,
    }

    impl Setup {
        fn new(text: &str) -> Self {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("config.toml");
            fs::write(&path, text).unwrap();
            let session = Session::new(path.clone(), config::read(&path).unwrap());
            let updates = Rc::new(RefCell::new(Vec::new()));
            let log = updates.clone();
            session.listen(move |update| log.borrow_mut().push(update));
            Self {
                _directory: directory,
                path,
                session,
                updates,
            }
        }

        fn rename(&self, name: &str) {
            let change = |config: &mut Config| config.pages[0].name = name.into();
            self.session.change(Title::PageRenamed, change).unwrap();
        }

        fn page(&self) -> String {
            let config = config::read(&self.path).unwrap().unwrap();
            config.pages[0].name.clone()
        }

        async fn until(&self, is_reached: impl Fn(&Self) -> bool) {
            let end = Instant::now() + Duration::from_secs(10);
            while !is_reached(self) {
                assert!(Instant::now() < end, "{:?}", self.updates);
                glib::timeout_future(Duration::from_millis(2)).await;
            }
        }

        async fn until_last(&self, update: Update) {
            self.until(|setup| setup.updates.borrow().last() == Some(&update))
                .await;
        }
    }

    /// On a main loop of its own.
    fn run(test: impl Future<Output = ()>) {
        let _german = speak(Language::De);
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| context.block_on(test))
            .unwrap();
    }

    #[test]
    fn a_change_reaches_the_file_after_a_pause() {
        run(async {
            let setup = Setup::new(DEFAULT);
            let start = Instant::now();
            setup.rename("N");
            setup.rename("Neu");
            assert_eq!(*setup.updates.borrow(), [Update::Edited, Update::Edited]);
            setup.until(|setup| setup.page() == "Neu").await;
            assert!(start.elapsed() >= Duration::from_millis(300));
            setup.until_last(Update::Status).await;
            assert!(setup.session.store().is_saved());
            setup.session.undo();
            assert_eq!(setup.updates.borrow().last(), Some(&Update::Replaced));
            setup.until(|setup| setup.page() == "Apps").await;
            assert_eq!(fs::read_to_string(&setup.path).unwrap(), DEFAULT);
        });
    }

    #[test]
    fn finishing_does_not_wait_for_the_pause() {
        run(async {
            let setup = Setup::new(DEFAULT);
            let start = Instant::now();
            setup.session.finish().await.unwrap();
            setup.rename("Neu");
            setup.session.finish().await.unwrap();
            assert_eq!(setup.page(), "Neu");
            assert!(start.elapsed() < Duration::from_millis(290));
        });
    }

    #[test]
    fn finishing_waits_two_seconds_at_most() {
        run(async {
            let setup = Setup::new(DEFAULT);
            fs::remove_file(&setup.path).unwrap();
            let fifo = CString::new(setup.path.as_os_str().as_bytes()).unwrap();
            // SAFETY: a valid string.
            assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
            setup.rename("Neu");
            let start = Instant::now();
            let reason = setup.session.finish().await.unwrap_err();
            assert!(reason.contains("dauert"), "{reason}");
            let waited = start.elapsed();
            assert!((2.0..4.0).contains(&waited.as_secs_f32()), "{waited:?}");
            // Lets the other thread go.
            fs::write(&setup.path, "").unwrap();
        });
    }

    #[test]
    fn finishing_says_what_has_gone_wrong() {
        run(async {
            let setup = Setup::new(DEFAULT);
            fs::remove_file(&setup.path).unwrap();
            setup.rename("Neu");
            let reason = setup.session.finish().await.unwrap_err();
            assert!(reason.contains("gibt es nicht mehr"), "{reason}");
            // The change is still there, for the next attempt.
            fs::write(&setup.path, DEFAULT).unwrap();
            setup.session.finish().await.unwrap();
            assert_eq!(setup.page(), "Neu");

            fs::write(&setup.path, DEFAULT).unwrap();
            setup.rename("Noch neuer");
            let reason = setup.session.finish().await.unwrap_err();
            assert!(reason.contains("Fassung"), "{reason}");
            assert_eq!(setup.page(), "Apps");
            setup.session.resolve(Version::Mine).unwrap();
            setup.session.finish().await.unwrap();
            assert_eq!(setup.page(), "Noch neuer");
        });
    }

    #[test]
    fn a_deleted_file_can_be_written_again() {
        // Whether the window knows the exact text already.
        for has_written in [false, true] {
            run(async move {
                let setup = Setup::new(DEFAULT);
                let gone = |setup: &Setup| setup.session.store().problem() == Some(Problem::Gone);
                let backup = setup.path.with_extension("toml.bak");
                let mut expected = DEFAULT.replace("\"Apps\"", "\"Neu\"");
                if has_written {
                    let edited = DEFAULT.replacen('#', "# Meins\n#", 1);
                    fs::write(&setup.path, &edited).unwrap();
                    setup.rename("Vorher");
                    setup.session.finish().await.unwrap();
                    expected = edited.replace("\"Apps\"", "\"Neu\"");
                }
                fs::write(&backup, "von früher").unwrap();
                fs::remove_file(&setup.path).unwrap();
                setup.rename("Neu");
                setup.until(gone).await;
                // It is not written again by itself, but changes go on.
                assert!(!setup.path.exists());
                assert!(setup.session.store().is_editable());
                setup.session.create_file();
                setup.until(|setup| setup.session.store().is_saved()).await;
                assert_eq!(setup.session.store().problem(), None);
                assert_eq!(fs::read_to_string(&setup.path).unwrap(), expected);
                assert_eq!(fs::read_to_string(&backup).unwrap(), "von früher");
                setup.session.undo();
                setup.session.finish().await.unwrap();
                assert_eq!(setup.page(), "Apps");
            });
        }
    }

    #[test]
    fn a_file_that_is_there_again_is_not_replaced() {
        run(async {
            let setup = Setup::new(DEFAULT);
            fs::remove_file(&setup.path).unwrap();
            setup.rename("Neu");
            setup.session.finish().await.unwrap_err();
            let other = DEFAULT.replace("\"System\"", "\"Außen\"");
            fs::write(&setup.path, &other).unwrap();
            setup.session.create_file();
            setup
                .until(|setup| setup.session.store().problem() == Some(Problem::Conflict))
                .await;
            assert_eq!(fs::read_to_string(&setup.path).unwrap(), other);
        });
    }

    /// Such as if it is deleted right after an editor has saved it.
    #[test]
    fn a_file_that_disappears_before_it_is_read_can_be_written_again() {
        run(async {
            let setup = Setup::new(DEFAULT);
            setup.rename("Neu");
            setup
                .session
                .store
                .borrow_mut()
                .written(Err(ApplyError::Changed));
            // Without a write in progress that says nothing.
            assert!(!setup.session.store().is_unread());
            let write = setup
                .session
                .store
                .borrow_mut()
                .poll(Instant::now() + PATIENCE);
            assert!(write.is_some());
            setup
                .session
                .store
                .borrow_mut()
                .written(Err(ApplyError::Changed));
            fs::remove_file(&setup.path).unwrap();
            setup.session.work();
            setup
                .until(|setup| setup.session.store().problem() == Some(Problem::Gone))
                .await;
            setup.session.create_file();
            setup
                .until(|setup| setup.path.exists() && setup.page() == "Neu")
                .await;
        });
    }

    #[test]
    fn a_directory_without_permission_is_a_problem_but_no_loss() {
        run(async {
            let setup = Setup::new(DEFAULT);
            let directory = setup.path.parent().unwrap();
            let allow = |mode| {
                fs::set_permissions(directory, fs::Permissions::from_mode(mode)).unwrap();
            };
            allow(0o500);
            setup.rename("Neu");
            setup
                .until(|setup| setup.session.store().problem().is_some())
                .await;
            let reason = setup.session.store().problem().unwrap().to_string();
            assert!(reason.contains("schreibgeschützt"), "{reason}");
            assert_eq!(setup.page(), "Apps");
            allow(0o700);
            setup.session.retry();
            setup.until(|setup| setup.page() == "Neu").await;
        });
    }

    #[test]
    fn reading_again_shows_changes_from_outside() {
        run(async {
            let setup = Setup::new(DEFAULT);
            fs::write(&setup.path, DEFAULT.replace("\"Apps\"", "\"Außen\"")).unwrap();
            setup.session.read_again();
            setup.until_last(Update::Reloaded).await;
            assert_eq!(setup.session.store().current().pages[0].name, "Außen");

            // Its own writes are nothing new, even if it hears of them late.
            setup.rename("Neu");
            setup.until(|setup| setup.page() == "Neu").await;
            setup.rename("Neuer");
            setup.session.read_again();
            setup.until(|setup| setup.page() == "Neuer").await;
            setup.session.read_again();
            setup.until(|setup| !setup.session.is_busy.get()).await;
            let count = |update| {
                let updates = setup.updates.borrow();
                updates.iter().filter(|&other| *other == update).count()
            };
            assert_eq!(count(Update::Reloaded), 1);
            assert_eq!(setup.session.store().problem(), None);

            // Gone for a moment.
            fs::remove_file(&setup.path).unwrap();
            setup.session.read_again();
            setup.until(|setup| !setup.session.is_busy.get()).await;
            assert_eq!(setup.session.store().problem(), None);
        });
    }

    /// Whether or not the window has heard of it before the first undo.
    #[test]
    fn undo_goes_all_the_way_back_after_an_editor_has_changed_only_text() {
        let deleted = || Title::KeyDeleted("Taste".into());
        let edits: [fn(String) -> String; 2] = [
            |text| text.replacen('#', "# Notiz\n#", 1),
            |text| text + "\n",
        ];
        for (index, count, is_told) in
            (0..2).flat_map(|index| [(index, 2, true), (index, 3, false), (index, 3, true)])
        {
            run(async move {
                let setup = Setup::new(DEFAULT);
                let saved = async || {
                    let is_done = |setup: &Setup| {
                        !setup.session.is_busy.get() && setup.session.store().is_saved()
                    };
                    setup.until(is_done).await;
                    assert_eq!(setup.session.store().problem(), None);
                    let file = config::read(&setup.path).unwrap().unwrap();
                    assert_eq!(file, *setup.session.store().current());
                    file
                };
                let mut states = vec![saved().await];
                for _ in 0..count {
                    let delete = |config: &mut Config| drop(config.pages[0].keys.remove(0));
                    setup.session.change(deleted(), delete).unwrap();
                    states.push(saved().await);
                }
                let edited = edits[index](fs::read_to_string(&setup.path).unwrap());
                fs::write(&setup.path, &edited).unwrap();
                if is_told {
                    setup.session.read_again();
                }
                for state in states.iter().rev().skip(1) {
                    let title = setup.session.store().undo_title().cloned();
                    assert_eq!(title, Some(deleted()));
                    setup.session.undo();
                    assert_eq!(saved().await, *state, "{index} {count} {is_told}");
                }
                assert_eq!(setup.session.store().undo_title(), None);
                for state in &states[1..] {
                    setup.session.redo();
                    assert_eq!(saved().await, *state, "{index} {count} {is_told}");
                }
                // What the editor has saved is still there.
                assert_eq!(fs::read_to_string(&setup.path).unwrap(), edited);
            });
        }
    }

    #[test]
    fn a_file_that_is_valid_again_is_read_instead_of_restored() {
        run(async {
            let setup = Setup::new("[[page]");
            fs::write(setup.path.with_extension("toml.bak"), DEFAULT).unwrap();
            // Nobody has told the window yet.
            let repaired = DEFAULT.replace("\"Apps\"", "\"Repariert\"");
            fs::write(&setup.path, &repaired).unwrap();
            setup.session.restore_backup();
            setup
                .until(|setup| !setup.session.is_busy.get() && !setup.updates.borrow().is_empty())
                .await;
            assert_eq!(*setup.updates.borrow(), [Update::Reloaded]);
            assert_eq!(setup.session.store().problem(), None);
            assert_eq!(fs::read_to_string(&setup.path).unwrap(), repaired);
        });
    }

    #[test]
    fn a_file_that_has_changed_but_is_still_broken_is_mentioned() {
        run(async {
            let setup = Setup::new("[[page]");
            fs::write(&setup.path, "[[page]]\nname = 1\n").unwrap();
            // As if somebody had saved it while the backup was being restored.
            setup.session.backup_refused();
            setup.session.work();
            setup.until(|setup| !setup.session.is_busy.get()).await;
            let updates = setup.updates.take();
            assert!(
                matches!(&updates[..], [Update::BackupFailed(reason)] if reason.contains("fehlerhaft")),
                "{updates:?}"
            );
            let line = |setup: &Setup| match setup.session.store().problem() {
                Some(Problem::Broken(error)) => error.line,
                _ => None,
            };
            assert_eq!(line(&setup), Some(2));
            // Only once.
            setup.session.read_again();
            setup.until(|setup| !setup.session.is_busy.get()).await;
            assert_eq!(setup.updates.take(), [Update::Status]);
        });
    }

    /// Whoever has asked for the backup hears what has become of it.
    #[test]
    fn a_refusal_is_mentioned_even_if_the_file_is_gone_by_then() {
        run(async {
            let setup = Setup::new("[[page]");
            fs::remove_file(&setup.path).unwrap();
            setup.session.backup_refused();
            setup.session.work();
            setup.until(|setup| !setup.session.is_busy.get()).await;
            let updates = setup.updates.take();
            assert!(
                matches!(&updates[..], [Update::BackupFailed(reason)] if reason.contains("gibt es")),
                "{updates:?}"
            );
            // Only once.
            setup.session.read_again();
            setup.until(|setup| !setup.session.is_busy.get()).await;
            assert_eq!(setup.updates.take(), []);
        });
    }

    #[test]
    fn a_broken_file_is_replaced_by_its_backup() {
        run(async {
            let setup = Setup::new("[[page]");
            assert!(!setup.session.has_backup());
            setup.session.restore_backup();
            setup
                .until(|setup| {
                    matches!(setup.updates.borrow().last(), Some(Update::BackupFailed(_)))
                })
                .await;

            fs::write(setup.path.with_extension("toml.bak"), DEFAULT).unwrap();
            setup.session.read_again();
            setup.until(|setup| setup.session.has_backup()).await;
            setup.session.restore_backup();
            setup.until_last(Update::BackupRestored).await;
            assert_eq!(setup.session.store().problem(), None);
            assert_eq!(*setup.session.store().current(), parse(DEFAULT).unwrap());
            assert!(!setup.session.has_backup());
        });
    }
}
