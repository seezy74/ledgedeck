//! The only programs that this window runs, always with the same arguments: one
//! to read the log of the deck and one to start it.

use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gtk::{gio, glib};

use crate::fl;

const LOG: [&str; 8] = [
    "--user",
    "-u",
    "ledgedeck",
    "-n",
    "200",
    "--no-pager",
    "--quiet",
    "--no-hostname",
];
const RESTART: [&str; 3] = ["--user", "restart", "ledgedeck"];
/// How `systemctl` ends if there is no such unit.
const NOT_INSTALLED: i32 = 5;
const LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restart {
    Done,
    /// The deck has not been set up as a service.
    NotInstalled,
    /// As a sentence.
    Failed(String),
}

/// Where the programs are.
pub struct Programs {
    pub journalctl: PathBuf,
    pub systemctl: PathBuf,
}

impl Default for Programs {
    /// Wherever the system finds them.
    fn default() -> Self {
        Self {
            journalctl: "journalctl".into(),
            systemctl: "systemctl".into(),
        }
    }
}

impl Programs {
    /// The latest messages of the deck, the last one at the end.
    pub async fn log(&self) -> Result<String, String> {
        let end = run(&self.journalctl, &LOG).await?;
        if end.status != Some(0) {
            return Err(end.failure("journalctl"));
        }
        let lines: Vec<_> = end.output.lines().map(with_one_time).collect();
        Ok(lines.join("\n"))
    }

    /// Starts the deck if it is not running.
    pub async fn restart(&self) -> Restart {
        match run(&self.systemctl, &RESTART).await {
            Ok(end) => match end.status {
                Some(0) => Restart::Done,
                Some(NOT_INSTALLED) => Restart::NotInstalled,
                _ => Restart::Failed(end.failure("systemctl")),
            },
            Err(reason) => Restart::Failed(reason),
        }
    }
}

/// The journal says when a message has come, in local time. The deck begins its own
/// messages with the same in UTC, which would only confuse.
fn with_one_time(line: &str) -> Cow<'_, str> {
    let own = line.split_once("]: ").and_then(|(source, message)| {
        let (time, message) = message.split_once(' ')?;
        let is_time = time.ends_with('Z')
            && time.as_bytes().get(10) == Some(&b'T')
            && time.starts_with(|first: char| first.is_ascii_digit());
        is_time.then(|| format!("{source}]: {}", message.trim_start()))
    });
    own.map_or(Cow::Borrowed(line), Cow::Owned)
}

struct End {
    /// `None` after a signal.
    status: Option<i32>,
    output: String,
    errors: String,
}

impl End {
    fn failure(&self, program: &str) -> String {
        match self.errors.lines().next() {
            Some(line) => fl!("tool-says", name = program, line = line),
            None => fl!("tool-failed", name = program),
        }
    }
}

async fn run(program: &Path, arguments: &[&str]) -> Result<End, String> {
    let name = &program.display().to_string();
    let reason = |error: glib::Error| error.to_string();
    let mut command = vec![program.as_os_str()];
    command.extend(arguments.iter().map(OsStr::new));
    let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    let process = gio::Subprocess::newv(&command, flags)
        .map_err(|error| fl!("tool-not-starting", name = name, error = reason(error)))?;
    let end = glib::future_with_timeout(LIMIT, process.communicate_future(None)).await;
    let (output, errors) = match end {
        Ok(end) => {
            end.map_err(|error| fl!("tool-silent-because", name = name, error = reason(error)))?
        }
        Err(_) => {
            process.force_exit();
            return Err(fl!("tool-silent", name = name));
        }
    };
    let text = |bytes: Option<glib::Bytes>| {
        let bytes = bytes.unwrap_or_else(|| glib::Bytes::from_static(b""));
        // A text field takes no zeros.
        let text = String::from_utf8_lossy(&bytes).replace('\0', "\u{fffd}");
        text.trim_end().to_owned()
    };
    Ok(End {
        status: process.has_exited().then(|| process.exit_status()),
        output: text(output),
        errors: text(errors),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use tempfile::TempDir;

    use super::*;

    /// Both programs are this script, which also writes down how it was called.
    fn fakes(script: &str) -> (TempDir, Programs) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("fake");
        let calls = directory.path().join("calls");
        let text = format!("#!/bin/sh\necho \"$@\" >>'{}'\n{script}\n", calls.display());
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let programs = Programs {
            journalctl: path.clone(),
            systemctl: path,
        };
        (directory, programs)
    }

    fn run<T>(test: impl Future<Output = T>) -> T {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| context.block_on(test))
            .unwrap()
    }

    #[test]
    fn the_log_is_read_with_fixed_arguments() {
        let (directory, programs) =
            fakes("printf 'a[1]: 2026-01-02T03:04:05Z  WARN eins\\nzw\\377i\\000\\n'");
        assert_eq!(
            run(programs.log()).unwrap(),
            "a[1]: WARN eins\nzw\u{fffd}i\u{fffd}"
        );
        let calls = fs::read_to_string(directory.path().join("calls")).unwrap();
        assert_eq!(
            calls,
            "--user -u ledgedeck -n 200 --no-pager --quiet --no-hostname\n"
        );
    }

    #[test]
    fn every_line_has_one_time_and_that_is_the_local_one() {
        let shown = |line: &str| with_one_time(line).into_owned();
        assert_eq!(
            shown(
                "Jan 02 03:04:05 ledgedeck[42]: 2026-01-02T03:04:05.000000Z  INFO ledgedeck::x: a: b"
            ),
            "Jan 02 03:04:05 ledgedeck[42]: INFO ledgedeck::x: a: b"
        );
        for other in [
            "Jan 02 03:04:05 systemd[1]: Started LedgeDeck.",
            "Jan 02 03:04:05 ledgedeck[42]: Fehler: 2026-01-02T03:04:05Z",
            "Jan 02 03:04:05 ledgedeck[42]: Zuletzt am 02.01.",
            "                              2. Zeile",
            "",
        ] {
            assert_eq!(shown(other), other);
        }
    }

    #[test]
    fn a_log_that_cannot_be_read_is_explained() {
        let (_directory, programs) = fakes("echo 'No access' >&2; exit 1");
        let reason = run(programs.log()).unwrap_err();
        assert!(reason.contains("No access"), "{reason}");
        let missing = Programs {
            journalctl: "/nowhere/journalctl".into(),
            ..Programs::default()
        };
        let reason = run(missing.log()).unwrap_err();
        assert!(reason.contains("journalctl"), "{reason}");
    }

    #[test]
    fn restarting_tells_a_missing_service_from_a_failure() {
        let (directory, programs) = fakes("exit 0");
        assert_eq!(run(programs.restart()), Restart::Done);
        let calls = fs::read_to_string(directory.path().join("calls")).unwrap();
        assert_eq!(calls, "--user restart ledgedeck\n");
        let (_directory, programs) = fakes("echo 'not found' >&2; exit 5");
        assert_eq!(run(programs.restart()), Restart::NotInstalled);
        let (_directory, programs) = fakes("echo 'Job failed' >&2; exit 1");
        let Restart::Failed(reason) = run(programs.restart()) else {
            panic!("no failure");
        };
        assert!(reason.contains("Job failed"), "{reason}");
    }
}
