//! What a key does: starting programs, running commands, switching workspaces.
//! Nothing here goes through a shell. Errors and the log name the program but
//! not its arguments, which could hold secrets.

use std::env;
use std::fmt::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, ChildStderr, Command};
use tokio::time::timeout;

use crate::config::Action;
use crate::fl;

/// A program that fails later than this counts as started.
const WINDOW: Duration = Duration::from_secs(2);
/// For what is still in the pipe once the program has ended.
const DRAIN: Duration = Duration::from_millis(50);
/// Characters of a program's output that reach the log.
const QUOTED: usize = 500;

/// The command line of an action; `None` if the deck handles it itself.
pub fn argv(action: &Action) -> Option<Vec<String>> {
    Some(match action {
        Action::Launch { command } => launch(command),
        Action::Run { command } => command.clone(),
        Action::Workspace { name } => {
            // Hyprland takes a bare number as an ID, everything else needs saying.
            let prefix = if name.bytes().all(|byte| byte.is_ascii_digit()) {
                ""
            } else {
                "name:"
            };
            let target = lua_string(&format!("{prefix}{name}"));
            let focus = format!("hl.dsp.focus({{ workspace = {target} }})");
            vec!["hyprctl".into(), "dispatch".into(), focus]
        }
        Action::HideDeck => return None,
        Action::Settings => launch(&[own_path(), "settings".into()]),
    })
}

fn launch(command: &[String]) -> Vec<String> {
    let mut argv = ["uwsm", "app", "--"].map(str::to_owned).to_vec();
    argv.extend_from_slice(command);
    argv
}

/// The service does not find `~/.local/bin` in its search path.
fn own_path() -> String {
    let path = env::current_exe().ok();
    path.and_then(|path| in_place(path).into_os_string().into_string().ok())
        .unwrap_or_else(|| "ledgedeck".into())
}

/// After an update the kernel marks the path of the program that is still
/// running, while the new one is in its old place.
fn in_place(path: PathBuf) -> PathBuf {
    let old = path
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"));
    match old.map(PathBuf::from) {
        Some(old) if old.exists() && !path.exists() => old,
        _ => path,
    }
}

/// A Lua literal that cannot be left from the inside.
fn lua_string(text: &str) -> String {
    let mut literal = String::from("\"");
    for character in text.chars() {
        match character {
            '\\' | '"' => literal.extend(['\\', character]),
            // Always three digits, so that a digit after it is not taken in.
            control if control.is_ascii_control() => {
                write!(literal, "\\{:03}", u32::from(control)).expect("writing to a string");
            }
            other => literal.push(other),
        }
    }
    literal.push('"');
    literal
}

/// Returns once the program has ended or has run for two seconds. An error
/// means it could not be started or failed within that time.
pub async fn run(action: &Action) -> anyhow::Result<()> {
    run_with(action, "hyprctl", WINDOW).await
}

async fn run_with(action: &Action, hyprctl: &str, window: Duration) -> anyhow::Result<()> {
    let Some(argv) = argv(action) else {
        return Ok(());
    };
    match action {
        Action::Workspace { .. } => dispatch(hyprctl, &argv[1..], window).await,
        Action::Launch { command } => start(&argv, &command[0], window).await,
        Action::Settings => start(&argv, "ledgedeck settings", window).await,
        _ => start(&argv, &argv[0], window).await,
    }
}

/// `hyprctl` can print an error and still exit successfully.
async fn dispatch(hyprctl: &str, arguments: &[String], window: Duration) -> anyhow::Result<()> {
    let call = Command::new(hyprctl)
        .args(arguments)
        .stdin(Stdio::null())
        .process_group(0)
        // Nothing may switch any more once the key has said that it failed.
        .kill_on_drop(true)
        .output();
    let output = timeout(window, call)
        .await
        .with_context(|| fl!("hyprctl-silent"))?
        .with_context(|| fl!("hyprctl-not-starting"))?;
    let answer = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || answer.trim() != "ok" {
        bail!(fl!(
            "workspace-not-switched",
            status = output.status.to_string(),
            output = end_of(&output.stdout),
            errors = end_of(&output.stderr)
        ));
    }
    Ok(())
}

/// Runs `argv`; `name` stands for it in messages.
async fn start(argv: &[String], name: &str, window: Duration) -> anyhow::Result<()> {
    let (program, arguments) = argv.split_first().with_context(|| fl!("command-empty"))?;
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        // Signals for the deck, such as Ctrl-C, are not meant for it.
        .process_group(0)
        .spawn()
        .with_context(|| fl!("program-not-starting", name = name))?;
    let stderr = child.stderr.take();
    let mut stderr = stderr.with_context(|| fl!("program-without-stderr"))?;
    let mut tail = Vec::new();

    // Read while waiting, or a talkative program would block on a full pipe.
    let ended = timeout(window, async {
        tokio::select! {
            status = child.wait() => status,
            () = keep_end(&mut stderr, &mut tail) => child.wait().await,
        }
    })
    .await;
    // Something else may hold the pipe open, so its end is not waited for long.
    let closed = ended.is_ok()
        && timeout(DRAIN, keep_end(&mut stderr, &mut tail))
            .await
            .is_ok();
    if !closed && let Err(error) = discard(stderr) {
        let error = error.to_string();
        tracing::warn!(
            "{}",
            fl!("program-output-not-taken", name = name, error = error)
        );
    }

    match ended {
        Ok(status) => {
            let status = status.with_context(|| fl!("program-lost", name = name))?;
            if !status.success() {
                bail!(fl!(
                    "program-failed",
                    name = name,
                    status = status.to_string(),
                    output = end_of(&tail)
                ));
            }
        }
        Err(_) => reap(child, name.to_owned()),
    }
    Ok(())
}

/// Reads to the end of the stream, holding on to its last bytes.
async fn keep_end(stream: &mut (impl AsyncRead + Unpin), tail: &mut Vec<u8>) {
    let mut chunk = [0; 4096];
    while let Ok(length @ 1..) = stream.read(&mut chunk).await {
        tail.extend_from_slice(&chunk[..length]);
        // A character has at most four bytes.
        let excess = tail.len().saturating_sub(4 * QUOTED);
        tail.drain(..excess);
    }
}

fn end_of(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let text = text.trim_end();
    let start = text.char_indices().rev().nth(QUOTED - 1);
    text[start.map_or(0, |(index, _)| index)..].to_owned()
}

/// Hands the pipe to a `cat` of its own. A program that outlives the deck would
/// otherwise be killed by its next message.
fn discard(stderr: ChildStderr) -> std::io::Result<()> {
    let child = Command::new("cat")
        .stdin::<Stdio>(stderr.try_into()?)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    reap(child, "cat".into());
    Ok(())
}

/// Waits in the background, so that no zombie stays behind.
fn reap(mut child: Child, name: String) {
    tokio::spawn(async move {
        match child.wait().await {
            Ok(status) => {
                let status = status.to_string();
                tracing::debug!("{}", fl!("program-ended", name = name, status = status));
            }
            Err(error) => {
                let error = error.to_string();
                tracing::debug!(
                    "{}",
                    fl!("program-lost-because", name = name, error = error)
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::thread;
    use std::time::Instant;

    use tempfile::TempDir;
    use tokio::runtime;

    use super::*;
    use crate::i18n::{Language, speak};

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }

    fn command(words: &[&str]) -> Action {
        Action::Run {
            command: strings(words),
        }
    }

    fn sh(script: &str, arguments: &[&Path]) -> Action {
        let mut command = strings(&["sh", "-c", script, "sh"]);
        command.extend(arguments.iter().map(|path| path.display().to_string()));
        Action::Run { command }
    }

    fn workspace(name: &str) -> Action {
        Action::Workspace { name: name.into() }
    }

    fn dispatch(name: &str) -> String {
        argv(&workspace(name)).unwrap().pop().unwrap()
    }

    async fn wait_until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn programs_are_started_through_uwsm() {
        let action = Action::Launch {
            command: strings(&["brave"]),
        };
        assert_eq!(
            argv(&action),
            Some(strings(&["uwsm", "app", "--", "brave"]))
        );
    }

    #[test]
    fn commands_are_taken_as_they_are() {
        let words = ["noctalia", "msg", "a b; $(c)"];
        assert_eq!(argv(&command(&words)), Some(strings(&words)));
    }

    #[test]
    fn the_settings_are_this_program_in_a_process_of_its_own() {
        let own = env::current_exe().unwrap();
        let expected = ["uwsm", "app", "--", own.to_str().unwrap(), "settings"];
        assert_eq!(argv(&Action::Settings), Some(strings(&expected)));
    }

    /// The kernel adds this to the path once `install.sh` has replaced the file.
    #[test]
    fn a_replaced_program_is_started_from_its_old_place() {
        let dir = TempDir::new().unwrap();
        let program = dir.path().join("ledgedeck");
        let replaced = dir.path().join("ledgedeck (deleted)");
        // As long as there is no new one, there is nothing better.
        assert_eq!(in_place(replaced.clone()), replaced);
        fs::write(&program, "").unwrap();
        assert_eq!(in_place(replaced.clone()), program);
        assert_eq!(in_place(program.clone()), program);
        // Somebody may really have called it that.
        fs::write(&replaced, "").unwrap();
        assert_eq!(in_place(replaced.clone()), replaced);
    }

    #[test]
    fn hiding_the_deck_is_no_command() {
        assert_eq!(argv(&Action::HideDeck), None);
    }

    #[test]
    fn a_named_workspace_is_focused_by_name() {
        let expected = [
            "hyprctl",
            "dispatch",
            "hl.dsp.focus({ workspace = \"name:gaming\" })",
        ];
        assert_eq!(argv(&workspace("gaming")), Some(strings(&expected)));
    }

    #[test]
    fn a_numbered_workspace_has_no_name_prefix() {
        assert_eq!(dispatch("3"), "hl.dsp.focus({ workspace = \"3\" })");
        assert_eq!(dispatch("12"), "hl.dsp.focus({ workspace = \"12\" })");
        assert_eq!(dispatch("3d"), "hl.dsp.focus({ workspace = \"name:3d\" })");
    }

    #[test]
    fn a_name_cannot_leave_the_lua_string() {
        let hostile = "a\" }) os.execute(\"x\") --\\\n\r\0\u{7}1\u{7f} ü";
        let expected = r#"hl.dsp.focus({ workspace = "name:a\" }) os.execute(\"x\") --\\\010\013\000\0071\127 ü" })"#;
        assert_eq!(dispatch(hostile), expected);
    }

    #[tokio::test]
    async fn an_unknown_program_is_an_error() {
        let action = command(&["ledgedeck-no-such-program", "secret-argument"]);
        let error = format!("{:#}", run(&action).await.unwrap_err());
        assert!(error.contains("ledgedeck-no-such-program"), "{error}");
        assert!(!error.contains("secret-argument"), "{error}");
    }

    #[tokio::test]
    async fn success_and_failure_follow_the_exit_status() {
        run(&command(&["true"])).await.unwrap();
        run(&command(&["false", "secret-argument"]))
            .await
            .unwrap_err();
        run(&Action::HideDeck).await.unwrap();
    }

    #[tokio::test]
    async fn a_failure_quotes_only_the_end_of_stderr() {
        let script = "printf 'BEGIN' >&2; head -c 100000 /dev/zero | tr '\\0' x >&2; \
                      printf 'THE END' >&2; exit 3";
        let error = format!("{:#}", run(&sh(script, &[])).await.unwrap_err());
        assert!(error.ends_with("xxTHE END"), "{error}");
        assert!(!error.contains("BEGIN"), "{error}");
        assert!(error.chars().count() < 600, "{}", error.len());
    }

    /// A launcher that exits and leaves something behind holding its stderr.
    #[tokio::test]
    async fn an_open_pipe_does_not_hide_the_exit() {
        let begin = Instant::now();
        let action = sh("sleep 3 & echo broken >&2; exit 1", &[]);
        let error = format!("{:#}", run(&action).await.unwrap_err());
        assert!(error.contains("broken"), "{error}");
        assert!(begin.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn a_program_still_running_counts_as_started_and_is_reaped() {
        let dir = TempDir::new().unwrap();
        let pid = dir.path().join("pid");
        let action = sh("echo $$ > \"$1\"; sleep 0.5; exit 1", &[&pid]);
        let begin = Instant::now();
        run_with(&action, "hyprctl", Duration::from_millis(100))
            .await
            .unwrap();
        assert!(begin.elapsed() < Duration::from_millis(400));
        let pid: u32 = fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
        let process = PathBuf::from(format!("/proc/{pid}"));
        // A zombie would still be there.
        wait_until("not reaped", || !process.exists()).await;
    }

    #[tokio::test]
    async fn a_program_has_its_own_process_group_and_no_input() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("out");
        let script = "read -r line && exit 1; \
                      [ \"$(cut -d' ' -f5 /proc/$$/stat)\" = $$ ] && echo own > \"$1\"";
        run(&sh(script, &[&out])).await.unwrap();
        assert_eq!(fs::read_to_string(out).unwrap(), "own\n");
    }

    /// Writing to a pipe nobody reads any more would kill it.
    #[test]
    fn a_program_survives_the_deck() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("out");
        let deck = runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let script = "sleep 0.4; echo late >&2; echo alive > \"$1\"";
        let action = sh(script, &[&out]);
        deck.block_on(run_with(&action, "hyprctl", Duration::from_millis(100)))
            .unwrap();
        drop(deck);
        let end = Instant::now() + Duration::from_secs(5);
        while !out.exists() {
            assert!(Instant::now() < end, "died");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn fake_hyprctl(dir: &TempDir, script: &str) -> String {
        let path = dir.path().join("hyprctl");
        // Written by a child, so that no test running in parallel can inherit a
        // descriptor open for writing, which would make executing it fail.
        let status = std::process::Command::new("sh")
            .args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\"", "sh"])
            .arg(&path)
            .arg(script)
            .status()
            .unwrap();
        assert!(status.success());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path.display().to_string()
    }

    async fn switch(script: &str) -> anyhow::Result<()> {
        let dir = TempDir::new().unwrap();
        let hyprctl = fake_hyprctl(&dir, script);
        run_with(&workspace("x y"), &hyprctl, Duration::from_secs(1)).await
    }

    /// Otherwise it could still switch after the key has said that it failed.
    #[tokio::test]
    async fn a_hanging_hyprctl_does_not_outlive_its_time() {
        let _german = speak(Language::De);
        let dir = TempDir::new().unwrap();
        let pid = dir.path().join("pid");
        let script = format!("echo $$ > '{}'; exec sleep 30", pid.display());
        let hyprctl = fake_hyprctl(&dir, &script);
        let window = Duration::from_millis(300);
        let error = run_with(&workspace("1"), &hyprctl, window).await;
        assert!(error.unwrap_err().to_string().contains("antwortet nicht"));
        let pid: u32 = fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
        let process = PathBuf::from(format!("/proc/{pid}"));
        wait_until("still there", || !process.exists()).await;
    }

    #[tokio::test]
    async fn a_workspace_needs_the_answer_ok() {
        let expected = "[ \"$1\" = dispatch ] && \
                        [ \"$2\" = 'hl.dsp.focus({ workspace = \"name:x y\" })' ] && echo ok";
        switch(expected).await.unwrap();
        let error = switch("echo 'error: no such thing'").await.unwrap_err();
        assert!(format!("{error:#}").contains("no such thing"), "{error:#}");
        switch("echo ok; exit 1").await.unwrap_err();
        switch("sleep 3").await.unwrap_err();
    }
}
