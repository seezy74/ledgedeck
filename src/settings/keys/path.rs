//! Where the deck looks for programs. It is a service, so that is often less than
//! where this window looks, which may come from a terminal.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use gtk::gio;
use gtk::prelude::*;

use crate::ui;

/// What a service gets if nobody has said anything else.
const STANDARD: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
/// The user's systemd answers at once, or it is not there.
const LIMIT: Duration = Duration::from_millis(300);

#[derive(Debug)]
pub struct SearchPath(String);

impl Default for SearchPath {
    fn default() -> Self {
        Self(STANDARD.into())
    }
}

impl SearchPath {
    /// That of all services of the user.
    pub fn of_deck() -> Self {
        let environment = ui::session_bus().ok().and_then(|bus| ask(&bus));
        Self::from(&environment.unwrap_or_default())
    }

    pub fn from(environment: &[String]) -> Self {
        let mut variables = environment.iter();
        let path = variables.find_map(|variable| variable.strip_prefix("PATH="));
        let path = path.filter(|path| !path.is_empty());
        path.map_or_else(Self::default, |path| Self(path.to_owned()))
    }

    /// Whether a service can start this program, by its name or its path.
    pub fn has(&self, program: &str) -> bool {
        if program.contains('/') {
            return is_executable(Path::new(program));
        }
        let mut directories = self.0.split(':');
        !program.is_empty()
            && directories.any(|directory| is_executable(&Path::new(directory).join(program)))
    }
}

/// Only reads.
fn ask(bus: &gio::DBusConnection) -> Option<Vec<String>> {
    let answer = bus.call_sync(
        Some("org.freedesktop.systemd1"),
        "/org/freedesktop/systemd1",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&("org.freedesktop.systemd1.Manager", "Environment").to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        LIMIT.as_millis() as i32,
        gio::Cancellable::NONE,
    );
    answer.ok()?.try_child_value(0)?.as_variant()?.get()
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|it| it.is_file() && it.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_looked_for_where_the_deck_does() {
        let directory = tempfile::tempdir().unwrap();
        let place = |name: &str, mode| {
            let path = directory.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            path.to_str().unwrap().to_owned()
        };
        place("system/tool", 0o755);
        place("system/text", 0o644);
        let own = place("home/own", 0o755);
        fs::create_dir(directory.path().join("system/folder")).unwrap();
        let system = directory.path().join("system");
        let environment = [
            "LANG=de_DE.UTF-8".to_owned(),
            "VSSCRIPT_PATH=/x".into(),
            format!("PATH=/nowhere:{}", system.display()),
        ];
        let path = SearchPath::from(&environment);
        assert!(path.has("tool"));
        for other in ["own", "text", "folder", "missing", ""] {
            assert!(!path.has(other), "{other}");
        }
        assert!(path.has(&own));
        assert!(!path.has("/nowhere/own"));
    }

    #[test]
    fn without_an_answer_it_is_the_usual_one() {
        for environment in [&[][..], &["PATH=".to_owned()]] {
            let path = SearchPath::from(environment);
            assert_eq!(path.0, STANDARD);
            assert!(path.has("sh"));
        }
    }
}
