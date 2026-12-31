//! Talking to Hyprland through its command socket.

use std::env;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::time::{sleep, timeout};

use crate::fl;

/// Part of the model name of the monitor the deck is shown on.
pub const DECK_MODEL: &str = "XENEON EDGE";

/// Hyprland makes the touched monitor the active one. Setting the mouse to its
/// own position triggers the regular check that undoes this. Running as one
/// piece inside Hyprland, it cannot collide with a real mouse movement.
/// `hl.dsp.focus({ monitor = … })` is no alternative: it moves the mouse.
const RESTORE: &str = "local a, c = hl.get_active_monitor(), hl.get_monitor_at_cursor(); \
if a and c and a.name ~= c.name then local p = hl.get_cursor_pos(); \
hl.dispatch(hl.dsp.cursor.move({ x = p.x, y = p.y })) end";

/// An attempt can fail while a game holds the mouse or Hyprland is busy.
const RETRY: Duration = Duration::from_millis(50);
const LIMIT: Duration = Duration::from_millis(1500);
const REPLY_LIMIT: Duration = Duration::from_millis(500);

/// Makes the monitor under the mouse the active one again after a touch,
/// without moving the mouse. Gives up with an error after 1.5 seconds.
pub async fn restore_monitor() -> anyhow::Result<()> {
    Socket::from_env()?.restore_monitor().await
}

/// Runs Lua code inside Hyprland.
pub async fn eval(lua: &str) -> anyhow::Result<()> {
    Socket::from_env()?.eval(lua).await
}

pub(crate) struct Socket(PathBuf);

impl Socket {
    fn from_env() -> anyhow::Result<Self> {
        let var =
            |name: &str| env::var_os(name).with_context(|| fl!("variable-not-set", name = name));
        let path = PathBuf::from(var("XDG_RUNTIME_DIR")?)
            .join("hypr")
            .join(var("HYPRLAND_INSTANCE_SIGNATURE")?)
            .join(".socket.sock");
        Ok(Self(path))
    }

    pub(crate) async fn restore_monitor(&self) -> anyhow::Result<()> {
        let mut last = None;
        let attempts = async {
            loop {
                match self.try_restore().await {
                    Ok(()) => return,
                    Err(error) => last = Some(error),
                }
                sleep(RETRY).await;
            }
        };
        if timeout(LIMIT, attempts).await.is_ok() {
            return Ok(());
        }
        let error = last.unwrap_or_else(|| anyhow!(fl!("hyprland-silent")));
        let milliseconds = LIMIT.as_millis().to_string();
        Err(error.context(fl!("hyprland-given-up", milliseconds = milliseconds)))
    }

    async fn try_restore(&self) -> anyhow::Result<()> {
        self.eval(RESTORE).await?;
        if self.deck_is_wrongly_active().await? {
            bail!(fl!("monitor-still-active"));
        }
        Ok(())
    }

    async fn deck_is_wrongly_active(&self) -> anyhow::Result<bool> {
        let monitors = self.query("monitors").await?;
        let deck = monitors.as_array().and_then(|monitors| {
            monitors.iter().find(|monitor| {
                monitor["focused"] == true
                    && monitor["model"]
                        .as_str()
                        .is_some_and(|model| model.contains(DECK_MODEL))
            })
        });
        let Some(deck) = deck else {
            return Ok(false);
        };
        let cursor = self.query("cursorpos").await?;
        let on_deck = contains(deck, &cursor).with_context(|| fl!("hyprland-unexpected"))?;
        Ok(!on_deck)
    }

    async fn eval(&self, lua: &str) -> anyhow::Result<()> {
        let reply = self.request(&format!("eval {lua}")).await?;
        match reply.trim() {
            "ok" => Ok(()),
            error => bail!(fl!("hyprland-says", error = error)),
        }
    }

    async fn query(&self, what: &str) -> anyhow::Result<Value> {
        let reply = self.request(&format!("j/{what}")).await?;
        serde_json::from_str(&reply).with_context(|| fl!("hyprland-unexpected"))
    }

    async fn request(&self, request: &str) -> anyhow::Result<String> {
        let exchange = async {
            let mut stream = UnixStream::connect(&self.0).await?;
            stream.write_all(request.as_bytes()).await?;
            let mut reply = String::new();
            stream.read_to_string(&mut reply).await?;
            anyhow::Ok(reply)
        };
        timeout(REPLY_LIMIT, exchange)
            .await
            .with_context(|| fl!("hyprland-silent"))?
            .with_context(|| fl!("hyprland-unavailable"))
    }
}

/// Whether the logical position lies on the monitor.
fn contains(monitor: &Value, position: &Value) -> Option<bool> {
    let scale = monitor["scale"].as_f64()?;
    let inside = |axis: &str, length: &str| {
        let start = monitor[axis].as_f64()?;
        let end = start + (monitor[length].as_f64()? / scale).round();
        Some((start..end).contains(&position[axis].as_f64()?))
    };
    Some(inside("x", "width")? && inside("y", "height")?)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use tokio::net::UnixListener;

    use super::*;

    const ON_DECK: &str = r#"{"x": 1100, "y": 1900}"#;
    pub(crate) const ELSEWHERE: &str = r#"{"x": 750, "y": 1073}"#;

    fn monitors(focused: &str) -> String {
        let monitor = |name, model, x, y, width, height, scale| {
            let focused = name == focused;
            format!(
                r#"{{"name":"{name}","model":"{model}","x":{x},"y":{y},"width":{width},"height":{height},"scale":{scale},"focused":{focused}}}"#
            )
        };
        let main = monitor("DP-1", "BEISPIEL 27", 0, 0, 5120, 2160, 1.25);
        let deck = monitor("DP-2", "XENEON EDGE", 1088, 1828, 2560, 720, 1.333_333_4);
        format!("[{main},{deck}]")
    }

    /// Answers requests on a socket in a temporary directory and records them.
    pub(crate) struct Fake {
        pub(crate) socket: Socket,
        requests: Arc<Mutex<Vec<String>>>,
        _dir: tempfile::TempDir,
    }

    impl Fake {
        fn new(mut reply: impl FnMut(&str) -> Option<String> + Send + 'static) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let socket = Socket(dir.path().join("socket"));
            let listener = UnixListener::bind(&socket.0).unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            tokio::spawn(async move {
                let mut silent = Vec::new();
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut buffer = [0; 1024];
                    let n = stream.read(&mut buffer).await.unwrap();
                    let request = String::from_utf8(buffer[..n].to_vec()).unwrap();
                    log.lock().unwrap().push(request.clone());
                    match reply(&request) {
                        Some(reply) => stream.write_all(reply.as_bytes()).await.unwrap(),
                        None => silent.push(stream),
                    }
                }
            });
            Self {
                socket,
                requests,
                _dir: dir,
            }
        }

        /// The deck's monitor is active until the `stuck`-th eval has been handled.
        pub(crate) fn switched_by_touch(stuck: usize, cursor: &'static str) -> Self {
            let mut evals = 0;
            Self::new(move |request| {
                Some(match request {
                    "j/monitors" if evals > stuck => monitors("DP-1"),
                    "j/monitors" => monitors("DP-2"),
                    "j/cursorpos" => cursor.into(),
                    _ => {
                        evals += 1;
                        "ok".into()
                    }
                })
            })
        }

        pub(crate) fn evals(&self) -> Vec<String> {
            let mut requests = self.requests.lock().unwrap().clone();
            requests.retain(|request| request.starts_with("eval "));
            requests
        }
    }

    #[tokio::test]
    async fn one_eval_is_enough_if_it_works() {
        let fake = Fake::switched_by_touch(0, ELSEWHERE);
        fake.socket.restore_monitor().await.unwrap();
        let evals = fake.evals();
        assert_eq!(evals.len(), 1);
        // Moves the mouse to where it already is, and only if necessary.
        assert!(evals[0].contains("if a and c and a.name ~= c.name then"));
        assert!(evals[0].contains("hl.dsp.cursor.move({ x = p.x, y = p.y })"));
        assert!(!evals[0].contains("focus"));
    }

    #[tokio::test]
    async fn retries_every_50_ms_while_the_deck_stays_active() {
        let fake = Fake::switched_by_touch(3, ELSEWHERE);
        let begin = Instant::now();
        fake.socket.restore_monitor().await.unwrap();
        assert_eq!(fake.evals().len(), 4);
        assert!(begin.elapsed() >= 3 * RETRY);
    }

    #[tokio::test]
    async fn gives_up_after_the_limit() {
        let fake = Fake::switched_by_touch(usize::MAX, ELSEWHERE);
        let begin = Instant::now();
        assert!(fake.socket.restore_monitor().await.is_err());
        assert!(begin.elapsed() >= LIMIT);
        assert!(begin.elapsed() < LIMIT + Duration::from_millis(500));
    }

    #[tokio::test]
    async fn the_deck_may_stay_active_while_the_mouse_is_on_it() {
        let fake = Fake::switched_by_touch(usize::MAX, ON_DECK);
        fake.socket.restore_monitor().await.unwrap();
        assert_eq!(fake.evals().len(), 1);
    }

    #[tokio::test]
    async fn eval_accepts_only_ok() {
        let fake = Fake::new(|request| {
            let good = request == "eval good()";
            Some(if good { "ok\n" } else { "error: nil value" }.into())
        });
        fake.socket.eval("good()").await.unwrap();
        let error = fake.socket.eval("bad()").await.unwrap_err();
        assert!(error.to_string().contains("nil value"), "{error}");
    }

    #[tokio::test]
    async fn an_unresponsive_hyprland_does_not_block() {
        let fake = Fake::new(|_| None);
        let begin = Instant::now();
        assert!(fake.socket.eval("x()").await.is_err());
        assert!(fake.socket.restore_monitor().await.is_err());
        assert!(begin.elapsed() < Duration::from_secs(3));
    }

    /// `trouble` answers every request until it returns nothing more. After
    /// that everything works.
    fn hiccup(mut trouble: impl FnMut(&str) -> Option<Option<String>> + Send + 'static) -> Fake {
        Fake::new(move |request| {
            trouble(request).unwrap_or_else(|| {
                Some(match request {
                    "j/monitors" => monitors("DP-1"),
                    "j/cursorpos" => ELSEWHERE.into(),
                    _ => "ok".into(),
                })
            })
        })
    }

    #[tokio::test]
    async fn retries_after_a_failed_eval() {
        let mut left = 2;
        let fake = hiccup(move |request| {
            let fails = request.starts_with("eval ") && left > 0;
            fails.then(|| {
                left -= 1;
                Some("error: busy".into())
            })
        });
        fake.socket.restore_monitor().await.unwrap();
        assert_eq!(fake.evals().len(), 3);
    }

    #[tokio::test]
    async fn retries_after_a_failed_check() {
        let mut left = 1;
        let fake = hiccup(move |request| {
            let fails = request == "j/monitors" && left > 0;
            fails.then(|| {
                left -= 1;
                Some("no json".into())
            })
        });
        fake.socket.restore_monitor().await.unwrap();
        assert_eq!(fake.evals().len(), 2);
    }

    #[tokio::test]
    async fn retries_after_a_missing_reply() {
        let mut left = 1;
        let fake = hiccup(move |_| {
            (left > 0).then(|| {
                left -= 1;
                None
            })
        });
        fake.socket.restore_monitor().await.unwrap();
        assert_eq!(fake.evals().len(), 2);
    }

    #[tokio::test]
    async fn a_lasting_error_is_retried_until_the_limit_and_named() {
        let fake = Fake::new(|_| Some("error: broken".into()));
        let begin = Instant::now();
        let error = fake.socket.restore_monitor().await.unwrap_err();
        assert!(begin.elapsed() >= LIMIT);
        assert!(fake.evals().len() > 10);
        assert!(format!("{error:#}").contains("broken"), "{error:#}");
    }
}
