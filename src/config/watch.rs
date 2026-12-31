use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use anyhow::Context;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use super::{Config, ConfigError, parse, read_error};
use crate::fl;
use crate::state::Event;

/// Editors write in several steps; the file is read once it has been quiet this long.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// More links than this in a row lead nowhere, as for the system itself.
const MAX_LINKS: usize = 40;

enum Signal {
    Changed,
    Stop,
}

struct Guard(mpsc::Sender<Signal>);

impl Drop for Guard {
    fn drop(&mut self) {
        // Not joined: the thread may be blocked on a full event channel.
        let _ = self.0.send(Signal::Stop);
    }
}

/// Sends the current content of `path`, then every change of it, until the
/// returned guard is dropped. A missing file sends nothing.
///
/// Directories are watched, because editors replace the file by renaming. If it
/// is a symbolic link, so is the directory of whatever it leads to.
pub fn watch(path: PathBuf, tx: async_channel::Sender<Event>) -> anyhow::Result<impl Drop> {
    path.file_name()
        .with_context(|| fl!("config-path-without-name"))?;

    let (signals, receiver) = mpsc::channel();
    let changed = signals.clone();
    let names = Names::default();
    let relevant = names.clone();
    let watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        if relevant.concerns(result) {
            let _ = changed.send(Signal::Changed);
        }
    })?;
    let mut places = Places {
        watcher,
        names,
        directories: HashSet::new(),
    };
    places.follow_links(&path)?;

    thread::Builder::new()
        .name("config-watch".into())
        .spawn(move || follow(&path, places, &receiver, &tx))?;
    Ok(Guard(signals))
}

/// The names of the file and of what it links to.
#[derive(Clone, Default)]
struct Names(Arc<Mutex<Vec<OsString>>>);

impl Names {
    fn lock(&self) -> MutexGuard<'_, Vec<OsString>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn concerns(&self, result: notify::Result<notify::Event>) -> bool {
        let event = match result {
            Ok(event) => event,
            Err(error) => {
                let error = error.to_string();
                tracing::warn!("{}", fl!("config-watch-error", error = error));
                // Something may have been missed.
                return true;
            }
        };
        // Access events include our own reads of the file.
        if matches!(event.kind, EventKind::Access(_)) {
            return false;
        }
        let names = self.lock();
        let is_ours = |path: &PathBuf| names.iter().any(|name| path.file_name() == Some(name));
        event.need_rescan() || event.paths.iter().any(is_ours)
    }
}

/// Where changes of the file can happen.
struct Places {
    watcher: RecommendedWatcher,
    names: Names,
    directories: HashSet<PathBuf>,
}

impl Places {
    /// To be called again after every change, as the links may lead elsewhere.
    /// An error if changes of the file itself will go unnoticed.
    fn follow_links(&mut self, path: &Path) -> anyhow::Result<()> {
        let files = with_targets(path);
        let names = files.iter().filter_map(|file| file.file_name());
        *self.names.lock() = names.map(OsStr::to_owned).collect();

        let directories: Vec<PathBuf> = files.iter().map(|file| directory_of(file)).collect();
        self.directories.retain(|known| {
            let needed = directories.contains(known);
            if !needed {
                // Fails if it has disappeared.
                let _ = self.watcher.unwatch(known);
            }
            needed
        });
        let mut own = Ok(());
        for (index, directory) in directories.into_iter().enumerate() {
            if self.directories.contains(&directory) {
                continue;
            }
            let watched = self
                .watcher
                .watch(&directory, RecursiveMode::NonRecursive)
                .with_context(|| {
                    let path = directory.display().to_string();
                    fl!("config-not-watched", path = path)
                });
            match watched {
                Ok(()) => {
                    self.directories.insert(directory);
                }
                Err(error) if index == 0 => own = Err(error),
                Err(error) => tracing::warn!("{error:#}"),
            }
        }
        own
    }
}

/// Without links in it, so that none is watched under two names.
fn directory_of(file: &Path) -> PathBuf {
    let directory = match file.parent() {
        Some(directory) if !directory.as_os_str().is_empty() => directory,
        _ => Path::new("."),
    };
    fs::canonicalize(directory).unwrap_or_else(|_| directory.to_owned())
}

/// The file and, as long as it is a symbolic link, what it leads to.
fn with_targets(path: &Path) -> Vec<PathBuf> {
    let mut files = vec![path.to_owned()];
    while files.len() <= MAX_LINKS
        && let Some(last) = files.last()
        && let Ok(target) = fs::read_link(last)
    {
        // An absolute target replaces the directory.
        let next = last.parent().unwrap_or(Path::new("")).join(target);
        files.push(next);
    }
    files
}

fn follow(
    path: &Path,
    mut places: Places,
    signals: &Receiver<Signal>,
    tx: &async_channel::Sender<Event>,
) {
    let mut seen = Seen::default();
    loop {
        if let Some(result) = seen.update(fs::read_to_string(path))
            && tx.send_blocking(Event::Config(result)).is_err()
        {
            return;
        }
        let Ok(Signal::Changed) = signals.recv() else {
            return;
        };
        loop {
            match signals.recv_timeout(DEBOUNCE) {
                Ok(Signal::Changed) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        // Before reading, so that no change in between goes unnoticed.
        if let Err(error) = places.follow_links(path) {
            tracing::warn!("{error:#}");
        }
    }
}

/// Remembers the last content so that only changes are reported.
#[derive(Default)]
struct Seen(Option<Result<String, ConfigError>>);

impl Seen {
    fn update(&mut self, read: io::Result<String>) -> Option<Result<Config, ConfigError>> {
        let content = match read {
            // Briefly absent while an editor renames; the next signal reads again.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            read => read.map_err(|error| read_error(&error)),
        };
        if self.0.as_ref() == Some(&content) {
            return None;
        }
        let result = content.as_deref().map_err(Clone::clone).and_then(parse);
        self.0 = Some(content);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use notify::event::{AccessKind, Flag, ModifyKind};

    use super::*;

    #[test]
    fn errors_are_logged_and_the_file_is_read_again() {
        #[derive(Clone, Default)]
        struct Log(Arc<Mutex<Vec<u8>>>);

        impl io::Write for Log {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().write(bytes)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .finish();
        let concerns = tracing::subscriber::with_default(subscriber, || {
            Names::default().concerns(Err(notify::Error::generic("no more watches")))
        });
        assert!(concerns);
        let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert!(text.contains("no more watches"), "{text}");
    }

    #[test]
    fn only_events_about_the_file_count() {
        let names = Names::default();
        names.lock().push("config.toml".into());
        let event = |kind: EventKind, name: &str| {
            Ok(notify::Event::new(kind).add_path(Path::new("/x").join(name)))
        };
        let modified = EventKind::Modify(ModifyKind::Any);
        assert!(names.concerns(event(modified, "config.toml")));
        assert!(!names.concerns(event(modified, "other.toml")));
        assert!(!names.concerns(event(EventKind::Access(AccessKind::Any), "config.toml")));
        let rescan = notify::Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert!(names.concerns(Ok(rescan)));
    }

    #[test]
    fn a_link_into_nowhere_does_not_end_the_watching() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        symlink(dir.path().join("missing/deck.toml"), &path).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let _guard = watch(path.clone(), tx).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, "[[page]]\nname = \"a\"\n").unwrap();
        for _ in 0..1000 {
            if matches!(rx.try_recv(), Ok(Event::Config(Ok(_)))) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("not noticed");
    }

    #[test]
    fn links_in_a_circle_come_to_an_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        symlink("a", &path).unwrap();
        assert_eq!(with_targets(&path).len(), MAX_LINKS + 1);
    }

    #[test]
    fn only_changed_content_is_reported() {
        let valid = "[[page]]\nname = \"a\"\n";
        let absent = || Err(io::Error::from(io::ErrorKind::NotFound));
        let mut seen = Seen::default();

        assert!(seen.update(absent()).is_none());
        assert!(seen.update(Ok(valid.into())).unwrap().is_ok());
        assert!(seen.update(Ok(valid.into())).is_none());
        assert!(seen.update(absent()).is_none());
        assert!(seen.update(Ok(valid.into())).is_none());
        assert!(seen.update(Ok(String::new())).unwrap().is_err());
        assert!(seen.update(Ok(String::new())).is_none());
        assert!(seen.update(Ok(valid.into())).unwrap().is_ok());
    }
}
