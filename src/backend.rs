//! Everything that is not user interface, on its own thread.

use std::io;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use tokio::runtime;
use tokio::time::Instant;

use crate::audio::{self, Audio};
use crate::config::Config;
use crate::discord::auth::TokenEndpoint;
use crate::discord::client::Services;
use crate::discord::{self, Input};
use crate::fl;
use crate::hass;
use crate::media::{self, MediaCmd};
use crate::pulse::{self, Pulse};
use crate::secrets::Keyring;
use crate::state::{Command, Event, KeyAction, LATE};
use crate::{actions, hypr};

/// The user interface's handle to the backend thread.
#[derive(Debug, Clone)]
pub struct Backend {
    keys: Sender<Message>,
    discord: Sender<Input>,
    media: Sender<(MediaCmd, Instant)>,
    audio: Audio,
    hass: Sender<hass::Input>,
    pulse: Pulse,
    interface: Pulse,
}

#[derive(Debug)]
struct Message {
    /// When the user has given it.
    at: Instant,
    /// A touch has made the deck's monitor the active one.
    touched: bool,
    actions: Vec<KeyAction>,
}

impl Backend {
    /// `events` is where the integrations report back, `runtime_dir` is
    /// `$XDG_RUNTIME_DIR` and `voice_file` normally
    /// [`guard::default_path`](discord::guard::default_path).
    pub fn start(
        events: Sender<Event>,
        runtime_dir: PathBuf,
        voice_file: PathBuf,
    ) -> io::Result<Self> {
        let (keys, messages) = async_channel::unbounded();
        let (discord, inputs) = async_channel::unbounded();
        let (media, media_commands) = async_channel::unbounded();
        let (hass, hass_inputs) = async_channel::unbounded();
        let (audio, inbox) = audio::channel();
        // The deck runs without the volume.
        if let Err(error) = audio::start(inbox, None, events.clone()) {
            let error = error.to_string();
            tracing::error!("{}", fl!("audio-no-volume", error = error));
        }
        let services = Services {
            runtime_dir,
            store: Keyring::unattended(),
            endpoint: TokenEndpoint::discord(),
        };
        let pulse = Pulse::new();
        let beating = pulse.clone();
        let interface = Pulse::new();
        let watched = interface.clone();
        let runtime = runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        thread::Builder::new()
            .name("backend".into())
            .spawn(move || {
                let execute = async |action| execute(action, &events);
                let refuse = |action| refuse(&action, &events);
                let work = async {
                    tokio::join!(
                        run(messages, hypr::restore_monitor, execute, refuse),
                        discord::client::run(services, voice_file, inputs, events.clone()),
                        media::run(None, media_commands, events.clone()),
                        hass::client::run(Keyring::unattended(), hass_inputs, events.clone()),
                    )
                };
                runtime.block_on(async {
                    tokio::select! {
                        _ = work => {}
                        () = beating.run() => {}
                        () = watched.stopped() => {
                            pulse::give_up(&fl!("interface-given-up"))
                        }
                    }
                });
            })?;
        Ok(Self {
            keys,
            discord,
            media,
            audio,
            hass,
            pulse,
            interface,
        })
    }

    /// To be called once every [`pulse::INTERVAL`] by the user interface. If
    /// that stops for good, the backend ends the program.
    pub fn interface_beats(&self) {
        self.interface.beat();
    }

    /// For how long the backend thread has given no sign of life.
    pub fn silence(&self) -> Duration {
        self.pulse.age()
    }

    /// Asks the integrations to forget what they know and to report again.
    pub fn refresh(&self) {
        self.to_discord(Input::Refresh);
        self.to_hass(hass::Input::Refresh);
    }

    /// Passes on what a valid configuration says about the integrations.
    pub fn configure(&self, config: &Config) {
        self.to_discord(Input::Configured(config.discord_client_id.clone()));
        self.to_hass(hass::Input::Configured(config.home.clone()));
    }

    /// Connects again with the tokens `ledgedeck setup discord` has stored.
    pub fn discord_login(&self, client_id: String) {
        self.to_discord(Input::NewLogin(client_id));
    }

    /// Connects to this address with the token `ledgedeck setup home-assistant`
    /// has stored.
    pub fn home_assistant_login(&self, url: String) {
        self.to_hass(hass::Input::NewLogin(url));
    }

    /// To be called for every touch. Restores the active monitor before any key
    /// action, so that whatever it opens does not end up below the deck. `at` is
    /// when the user has touched the deck, not when the program noticed.
    pub fn touched(&self, commands: Vec<Command>, at: std::time::Instant) {
        self.deliver(true, commands, at.into());
    }

    /// For commands in the middle of a touch, such as moving a slider.
    pub fn send(&self, commands: Vec<Command>, at: std::time::Instant) {
        self.deliver(false, commands, at.into());
    }

    /// Only key actions wait for the monitor. The integrations must not.
    fn deliver(&self, touched: bool, commands: Vec<Command>, at: Instant) {
        let mut actions = Vec::new();
        for command in commands {
            match command {
                Command::Run(action) => actions.push(action),
                Command::Discord(command) => self.to_discord(Input::Command(command, at)),
                Command::Hass(command) => self.to_hass(hass::Input::Command(command, at)),
                Command::Volume(command) => {
                    if !self.audio.send(command) {
                        report_stopped();
                    }
                }
                Command::Media(command) => {
                    if self.media.try_send((command, at)).is_err() {
                        report_stopped();
                    }
                }
            }
        }
        let message = Message {
            at,
            touched,
            actions,
        };
        if (message.touched || !message.actions.is_empty()) && self.keys.try_send(message).is_err()
        {
            report_stopped();
        }
    }

    fn to_discord(&self, input: Input) {
        if self.discord.try_send(input).is_err() {
            report_stopped();
        }
    }

    fn to_hass(&self, input: hass::Input) {
        if self.hass.try_send(input).is_err() {
            report_stopped();
        }
    }
}

fn report_stopped() {
    tracing::error!("{}", fl!("backend-stopped"));
}

/// Handles messages in order until the user interface is gone. Touches that
/// have piled up share one restore, so that their waiting times do not add up.
/// Whatever has waited too long by its turn is not carried out but refused.
async fn run(
    messages: Receiver<Message>,
    restore: impl AsyncFn() -> anyhow::Result<()>,
    execute: impl AsyncFn(KeyAction),
    refuse: impl Fn(KeyAction),
) {
    while let Ok(first) = messages.recv().await {
        let mut waiting = vec![first];
        while let Ok(message) = messages.try_recv() {
            waiting.push(message);
        }
        // Before the restore: that one belongs to the touch and does not make
        // it late.
        for message in &mut waiting {
            if message.at.elapsed() >= LATE {
                message.actions.drain(..).for_each(&refuse);
            }
        }
        if waiting.iter().any(|message| message.touched)
            && let Err(error) = restore().await
        {
            let error = format!("{error:#}");
            tracing::warn!("{}", fl!("monitor-not-restored", error = error));
        }
        for action in waiting.into_iter().flat_map(|message| message.actions) {
            execute(action).await;
        }
    }
}

/// Must not wait for the action, or one slow program would hold up every later
/// touch.
fn execute(action: KeyAction, events: &Sender<Event>) {
    let events = events.clone();
    tokio::spawn(async move {
        if let Err(error) = actions::run(&action.action).await {
            let KeyAction { page, key, .. } = action;
            let error = format!("{error:#}");
            tracing::warn!(page, key, "{}", fl!("action-failed", error = error));
            show_failure(&action, &events);
        }
    });
}

fn refuse(action: &KeyAction, events: &Sender<Event>) {
    let &KeyAction { page, key, .. } = action;
    tracing::warn!(page, key, "{}", fl!("key-too-late"));
    show_failure(action, events);
}

fn show_failure(action: &KeyAction, events: &Sender<Event>) {
    let failed = Event::ActionFailed {
        revision: action.revision,
        page: action.page,
        key: action.key,
    };
    // Unbounded; nobody listening means the deck is closing.
    let _ = events.try_send(failed);
}

#[cfg(test)]
mod tests {
    use anyhow::bail;
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::audio::{DeviceCmd, VolumeCmd};
    use crate::config::{self, Action};
    use crate::discord::{DiscordCmd, Voice};
    use crate::hass::HassCmd;
    use crate::hypr::tests::{ELSEWHERE, Fake};

    fn command(key: usize) -> Command {
        Command::Run(KeyAction {
            revision: 0,
            page: 0,
            key,
            action: Action::HideDeck,
        })
    }

    fn backend() -> (Backend, Receiver<Message>, Receiver<Input>) {
        let (media, _) = async_channel::unbounded();
        let (keys, messages) = async_channel::unbounded();
        let (discord, inputs) = async_channel::unbounded();
        let backend = Backend {
            keys,
            discord,
            media,
            audio: audio::channel().0,
            hass: async_channel::unbounded().0,
            pulse: Pulse::new(),
            interface: Pulse::new(),
        };
        (backend, messages, inputs)
    }

    fn now() -> std::time::Instant {
        std::time::Instant::now()
    }

    async fn log_of(calls: impl FnOnce(&Backend), restorable: bool) -> Vec<String> {
        let (backend, messages, _inputs) = backend();
        calls(&backend);
        drop(backend);
        let log = RefCell::new(Vec::new());
        let restore = async || {
            log.borrow_mut().push("restore".to_owned());
            // Everything else has to wait for the end of this.
            tokio::task::yield_now().await;
            log.borrow_mut().push("restored".to_owned());
            if restorable { Ok(()) } else { bail!("no") }
        };
        let execute = async |KeyAction { key, .. }| log.borrow_mut().push(format!("key {key}"));
        let refuse = |KeyAction { key, .. }| log.borrow_mut().push(format!("late {key}"));
        run(messages, restore, execute, refuse).await;
        log.into_inner()
    }

    #[tokio::test]
    async fn a_slow_action_delays_no_other_and_failures_are_reported() {
        let (events, failures) = async_channel::unbounded();
        let run = |key, script: &str| KeyAction {
            revision: 7,
            page: 1,
            key,
            action: Action::Run {
                command: ["sh", "-c", script].map(str::to_owned).into(),
            },
        };
        let failed = |key| Event::ActionFailed {
            revision: 7,
            page: 1,
            key,
        };
        let begin = Instant::now();
        execute(run(1, "sleep 1; exit 1"), &events);
        execute(run(2, "exit 0"), &events);
        execute(run(3, "exit 1"), &events);
        assert_eq!(failures.recv().await, Ok(failed(3)));
        assert!(begin.elapsed() < Duration::from_millis(900));
        assert_eq!(failures.recv().await, Ok(failed(1)));
        assert!(failures.is_empty());
    }

    #[tokio::test]
    async fn an_action_waits_until_the_monitor_is_restored() {
        let calls = |backend: &Backend| {
            backend.touched(vec![command(1)], now());
            backend.touched(vec![], now());
            backend.send(vec![command(2)], now());
        };
        let expected = ["restore", "restored", "key 1", "key 2"];
        assert_eq!(log_of(calls, true).await, expected);
    }

    /// A press from before the backend has hung must not start anything now.
    #[tokio::test]
    async fn a_key_older_than_two_seconds_is_refused_and_the_monitor_still_restored() {
        let ago = |ms| now() - Duration::from_millis(ms);
        let calls = |backend: &Backend| {
            backend.touched(vec![command(1), command(2)], ago(2000));
            backend.touched(vec![command(3)], ago(1500));
            backend.send(vec![command(4)], ago(60_000));
        };
        let expected = ["late 1", "late 2", "late 4", "restore", "restored", "key 3"];
        assert_eq!(log_of(calls, true).await, expected);
        // Nothing but a late touch: whatever comes next needs the monitor.
        let calls = |backend: &Backend| backend.touched(vec![], ago(60_000));
        assert_eq!(log_of(calls, true).await, ["restore", "restored"]);
    }

    /// Up to 1.5 seconds for an earlier restore and again for its own.
    #[tokio::test(start_paused = true)]
    async fn waiting_for_the_monitor_twice_does_not_make_a_key_late() {
        let (backend, messages, _inputs) = backend();
        let backend = RefCell::new(Some(backend));
        backend
            .borrow()
            .as_ref()
            .unwrap()
            .touched(vec![command(1)], now());
        let keys = RefCell::new(Vec::new());
        let restore = async || {
            if let Some(backend) = backend.take() {
                backend.touched(vec![command(2)], Instant::now().into_std());
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
            bail!("no")
        };
        let execute = async |KeyAction { key, .. }| keys.borrow_mut().push(key);
        run(messages, restore, execute, |_| panic!("late")).await;
        assert_eq!(keys.into_inner(), [1, 2]);
    }

    #[test]
    fn a_refused_key_shows_that_it_has_failed() {
        let (events, failures) = async_channel::unbounded();
        let Command::Run(action) = command(5) else {
            unreachable!()
        };
        refuse(&action, &events);
        let failed = Event::ActionFailed {
            revision: 0,
            page: 0,
            key: 5,
        };
        assert_eq!(failures.try_recv(), Ok(failed));
    }

    /// Not when the user interface got round to it.
    #[test]
    fn commands_carry_the_moment_of_the_touch() {
        let (mut backend, messages, discord) = backend();
        let (hass, home) = async_channel::unbounded();
        let (media, players) = async_channel::unbounded();
        (backend.hass, backend.media) = (hass, media);
        let at = now() - Duration::from_secs(3);
        let seen = Voice {
            mute: true,
            deaf: false,
        };
        let commands = vec![
            Command::Discord(DiscordCmd::ToggleMic { seen }),
            Command::Hass(HassCmd::Dim("light.a".into(), 40)),
            Command::Media(MediaCmd::Next),
            command(1),
        ];
        backend.touched(commands, at);
        let at = Instant::from(at);
        assert!(matches!(discord.try_recv(), Ok(Input::Command(_, then)) if then == at));
        assert!(matches!(home.try_recv(), Ok(hass::Input::Command(_, then)) if then == at));
        assert!(matches!(players.try_recv(), Ok((_, then)) if then == at));
        assert_eq!(messages.try_recv().unwrap().at, at);
    }

    /// The microphone must not wait up to 1.5 seconds for Hyprland.
    #[test]
    fn discord_commands_do_not_wait_for_the_monitor() {
        let (backend, messages, inputs) = backend();
        let seen = Voice {
            mute: true,
            deaf: false,
        };
        let tap = DiscordCmd::ToggleMic { seen };
        let mic = Command::Discord(tap);
        backend.touched(vec![mic.clone(), command(1)], now());
        assert!(matches!(inputs.try_recv(), Ok(Input::Command(command, _)) if command == tap));
        let message = messages.try_recv().unwrap();
        assert!(message.touched);
        assert_eq!(message.actions.len(), 1);

        // Nothing is left to do for the other queue.
        backend.send(vec![mic], now());
        assert_eq!(inputs.len(), 1);
        assert!(messages.is_empty());
    }

    #[test]
    fn media_commands_do_not_wait_for_the_monitor() {
        let (mut backend, messages, _inputs) = backend();
        let (media, commands) = async_channel::unbounded();
        backend.media = media;
        backend.touched(vec![Command::Media(MediaCmd::Next)], now());
        assert!(matches!(commands.try_recv(), Ok((MediaCmd::Next, _))));
        assert!(messages.try_recv().unwrap().actions.is_empty());
    }

    #[test]
    fn volume_commands_do_not_wait_for_the_monitor() {
        let (mut backend, messages, _inputs) = backend();
        let (audio, inbox) = audio::channel();
        backend.audio = audio;
        let command = DeviceCmd {
            device: 3,
            cmd: VolumeCmd::ToggleMute,
        };
        backend.touched(vec![Command::Volume(command)], now());
        assert_eq!(inbox.command(), Some(command));
        assert!(messages.try_recv().unwrap().actions.is_empty());
    }

    #[test]
    fn the_integrations_learn_what_is_configured() {
        let (mut backend, _messages, discord) = backend();
        let (hass, inputs) = async_channel::unbounded();
        backend.hass = hass;
        let text =
            "[[page]]\nname = \"a\"\n[discord]\nclient_id = \"1\"\n[home]\nurl = \"http://ha\"";
        let config = config::parse(text).unwrap();
        backend.configure(&config);
        assert_eq!(discord.try_recv(), Ok(Input::Configured(Some("1".into()))));
        assert!(config.home.is_some());
        let expected = hass::Input::Configured(config.home);
        assert_eq!(inputs.try_recv(), Ok(expected));

        backend.home_assistant_login("http://ha".into());
        assert_eq!(
            inputs.try_recv(),
            Ok(hass::Input::NewLogin("http://ha".into()))
        );
    }

    #[test]
    fn a_refresh_reaches_both_integrations() {
        let (mut backend, _messages, discord) = backend();
        let (hass, inputs) = async_channel::unbounded();
        backend.hass = hass;
        backend.refresh();
        assert_eq!(discord.try_recv(), Ok(Input::Refresh));
        assert_eq!(inputs.try_recv(), Ok(hass::Input::Refresh));
    }

    #[test]
    fn home_assistant_commands_do_not_wait_for_the_monitor() {
        let (mut backend, messages, _inputs) = backend();
        let (hass, inputs) = async_channel::unbounded();
        backend.hass = hass;
        let command = HassCmd::Dim("light.a".into(), 40);
        backend.touched(vec![Command::Hass(command.clone())], now());
        assert!(
            matches!(inputs.try_recv(), Ok(hass::Input::Command(other, _)) if other == command)
        );
        assert!(messages.try_recv().unwrap().actions.is_empty());
    }

    #[tokio::test]
    async fn a_drag_does_not_restore() {
        let calls = |backend: &Backend| backend.send(vec![command(1)], now());
        assert_eq!(log_of(calls, true).await, ["key 1"]);
    }

    /// Ten touches while Hyprland refuses must not wait 1.5 seconds each.
    #[tokio::test]
    async fn waiting_touches_share_one_restore() {
        let hyprland = Fake::switched_by_touch(usize::MAX, ELSEWHERE);
        let (backend, messages, _inputs) = backend();
        for key in 0..10 {
            backend.touched(vec![command(key)], now());
        }
        drop(backend);
        let keys = RefCell::new(Vec::new());
        let execute = async |KeyAction { key, .. }| keys.borrow_mut().push(key);
        let restores = Cell::new(0);
        let restore = async || {
            restores.set(restores.get() + 1);
            hyprland.socket.restore_monitor().await
        };
        let begin = Instant::now();
        run(messages, restore, execute, |_| panic!("late")).await;
        assert_eq!(restores.get(), 1);
        assert!(begin.elapsed() < Duration::from_secs(3));
        assert_eq!(keys.into_inner(), Vec::from_iter(0..10));
    }

    /// The touch came after the restore had begun, so it needs its own.
    #[tokio::test]
    async fn a_touch_during_a_restore_gets_another_one() {
        let (backend, messages, _inputs) = backend();
        let backend = RefCell::new(Some(backend));
        let log = RefCell::new(Vec::new());
        backend
            .borrow()
            .as_ref()
            .unwrap()
            .touched(vec![command(1)], now());
        let restore = async || {
            log.borrow_mut().push("restore".to_owned());
            if let Some(backend) = backend.take() {
                backend.touched(vec![command(2)], now());
            }
            Ok(())
        };
        let execute = async |KeyAction { key, .. }| log.borrow_mut().push(format!("key {key}"));
        run(messages, restore, execute, |_| panic!("late")).await;
        assert_eq!(log.into_inner(), ["restore", "key 1", "restore", "key 2"]);
    }

    #[tokio::test]
    async fn an_action_runs_even_if_restoring_fails() {
        let calls = |backend: &Backend| backend.touched(vec![command(1)], now());
        assert_eq!(log_of(calls, false).await, ["restore", "restored", "key 1"]);
    }
}
