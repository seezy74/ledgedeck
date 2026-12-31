//! The media integration against fake players on a private bus. The user's
//! session bus and players are never touched.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use ledgedeck::media::{self, MediaCmd, MediaState, Player, Status, cover_path, pick};
use ledgedeck::state::Event;
use tokio::time::Instant;
use zbus::{Connection, connection, interface};
use zbus::{OwnedVariant, Variant};

const PATH: &str = "/org/mpris/MediaPlayer2";

fn player(name: &str, status: Status, started: u64, active: u64) -> Player {
    Player {
        name: name.to_owned(),
        status,
        title: "t".to_owned(),
        started,
        active,
        ..Player::default()
    }
}

fn picked(players: &[Player]) -> Option<&str> {
    pick(players).map(|player| player.name.as_str())
}

#[test]
fn a_playing_player_comes_before_a_paused_one() {
    let players = [
        player("paused", Status::Paused, 9, 9),
        player("playing", Status::Playing, 1, 0),
    ];
    assert_eq!(picked(&players), Some("playing"));
}

#[test]
fn of_several_playing_ones_the_latest_start_counts() {
    let players = [
        player("first", Status::Playing, 1, 8),
        player("second", Status::Playing, 2, 3),
    ];
    assert_eq!(picked(&players), Some("second"));
}

#[test]
fn otherwise_the_one_active_last() {
    let players = [
        player("older", Status::Paused, 5, 2),
        player("last", Status::Stopped, 1, 4),
        player("never", Status::Paused, 0, 0),
    ];
    assert_eq!(picked(&players), Some("last"));
}

#[test]
fn a_stopped_player_without_metadata_is_none() {
    let mut empty = player("empty", Status::Stopped, 3, 3);
    empty.title.clear();
    assert_eq!(picked(std::slice::from_ref(&empty)), None);
    assert_eq!(picked(&[]), None);
    empty.status = Status::Paused;
    assert_eq!(picked(std::slice::from_ref(&empty)), Some("empty"));
}

#[test]
fn covers_come_from_local_files_only() {
    let path = |url| cover_path(url);
    let file = |path: &str| Some(PathBuf::from(path));
    assert_eq!(path("file:///tmp/a%20b/c.png"), file("/tmp/a b/c.png"));
    assert_eq!(path("file://localhost/x%C3%A4%23.jpg"), file("/xä#.jpg"));
    assert_eq!(path("https://example.org/a.png"), None);
    assert_eq!(path("data:image/png;base64,AAAA"), None);
    assert_eq!(path("file://otherhost/a.png"), None);
    assert_eq!(path("file:///a%2"), None);
    assert_eq!(path("file:///a%zz"), None);
    assert_eq!(path("file:///a%00b"), None);
    assert_eq!(path("file:relative"), None);
    assert_eq!(path(""), None);
}

/// A dbus-daemon of its own, without any activatable services.
struct Bus {
    daemon: Child,
    address: String,
    _dir: tempfile::TempDir,
}

impl Bus {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        let socket = dir.path().join("bus");
        std::fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>unix:path={}</listen>\
                 <policy context=\"default\"><allow send_destination=\"*\"/>\
                 <allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>",
                socket.display()
            ),
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            address: address.trim().to_owned(),
            _dir: dir,
        }
    }

    fn builder(&self) -> connection::Builder<'_> {
        connection::Builder::address(self.address.as_str())
    }

    /// Starts the integration on this bus.
    fn deck(&self) -> (Sender<(MediaCmd, Instant)>, Receiver<Event>) {
        let (commands, inputs) = async_channel::unbounded();
        let (events, states) = async_channel::unbounded();
        tokio::spawn(media::run(Some(self.address.clone()), inputs, events));
        (commands, states)
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[derive(Clone)]
struct Track {
    status: String,
    metadata: HashMap<String, Arc<OwnedVariant>>,
    can_next: bool,
    delay: Duration,
}

fn owned(value: impl Into<Variant<'static>>) -> Arc<OwnedVariant> {
    Arc::new(value.into().try_into().unwrap())
}

fn track(status: &str, title: &str) -> Track {
    Track {
        status: status.to_owned(),
        metadata: HashMap::from([("xesam:title".to_owned(), owned(title.to_owned()))]),
        can_next: true,
        delay: Duration::ZERO,
    }
}

struct Root {
    identity: String,
    /// How often the deck has asked. It asks for everything at once.
    reads: Arc<Mutex<usize>>,
}

impl Root {
    fn of(name: &str) -> Self {
        Self {
            identity: format!("Identity {name}"),
            reads: Arc::default(),
        }
    }
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    #[zbus(property)]
    fn identity(&self) -> String {
        *self.reads.lock().unwrap() += 1;
        self.identity.clone()
    }
}

struct Fake {
    track: Track,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Fake {
    fn play_pause(&self) {
        self.calls.lock().unwrap().push("PlayPause");
    }

    fn next(&self) {
        self.calls.lock().unwrap().push("Next");
    }

    fn previous(&self) {
        self.calls.lock().unwrap().push("Previous");
    }

    #[zbus(property)]
    async fn playback_status(&self) -> String {
        tokio::time::sleep(self.track.delay).await;
        self.track.status.clone()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        let copy =
            |(key, value): (&String, &Arc<OwnedVariant>)| (key.clone(), value.try_clone().unwrap());
        self.track.metadata.iter().map(copy).collect()
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.track.can_next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
}

struct Running {
    connection: Connection,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

impl Running {
    async fn start(bus: &Bus, name: &str, track: Track) -> Self {
        let calls = Arc::default();
        let fake = Fake {
            track,
            calls: Arc::clone(&calls),
        };
        let connection = bus
            .builder()
            .serve_at(PATH, Root::of(name))
            .serve_at(PATH, fake)
            .name(format!("org.mpris.MediaPlayer2.{name}"))
            .build()
            .await
            .unwrap();
        Self { connection, calls }
    }

    /// Changes the track and sends the signals a real player would send.
    async fn change(&self, change: impl FnOnce(&mut Track)) {
        let server = self.connection.object_server();
        let fake = server.interface::<_, Fake>(PATH).await.unwrap();
        let mut guard = fake.get_mut().await;
        change(&mut guard.track);
        let emitter = fake.signal_emitter();
        guard.playback_status_changed(emitter).await.unwrap();
        guard.metadata_changed(emitter).await.unwrap();
        guard.can_go_next_changed(emitter).await.unwrap();
    }

    async fn calls_after_a_moment(&self) -> Vec<&'static str> {
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.calls.lock().unwrap().clone()
    }
}

/// Skips states until one fits.
async fn until(
    events: &Receiver<Event>,
    fits: impl Fn(Option<&MediaState>) -> bool,
) -> Option<MediaState> {
    let wait = async {
        loop {
            if let Event::Media(state) = events.recv().await.unwrap()
                && fits(state.as_ref())
            {
                return state;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(8), wait)
        .await
        .expect("no fitting state")
}

async fn titled(events: &Receiver<Event>, title: &str) -> MediaState {
    until(events, |state| state.is_some_and(|s| s.title == title))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_player_is_shown_followed_and_forgotten() {
    let bus = Bus::start();
    let mut first = track("Playing", "Song\none");
    first.metadata.insert(
        "xesam:artist".to_owned(),
        owned(vec!["A".to_owned(), "B\tC".to_owned()]),
    );
    first.metadata.insert(
        "mpris:artUrl".to_owned(),
        owned("file:///tmp/a%20b.png".to_owned()),
    );
    // Already there when the deck starts.
    let running = Running::start(&bus, "one", first).await;
    let (_commands, events) = bus.deck();

    let state = titled(&events, "Song one").await;
    assert_eq!(state.artist, "A, B C");
    assert_eq!(state.cover, Some(PathBuf::from("/tmp/a b.png")));
    assert!(state.playing && state.can_next && state.can_prev && state.can_play_pause);

    running
        .change(|track| {
            track.status = "Paused".to_owned();
            track.can_next = false;
        })
        .await;
    let state = until(&events, |s| s.is_some_and(|s| !s.playing)).await;
    assert!(!state.unwrap().can_next);

    drop(running);
    until(&events, |state| state.is_none()).await;
}

#[tokio::test]
async fn commands_reach_the_active_player_without_guessing_the_result() {
    let bus = Bus::start();
    let (commands, events) = bus.deck();
    let mut limited = track("Playing", "Song");
    limited.can_next = false;
    let running = Running::start(&bus, "one", limited).await;
    titled(&events, "Song").await;

    for command in [MediaCmd::Next, MediaCmd::PlayPause, MediaCmd::Previous] {
        commands.send((command, Instant::now())).await.unwrap();
    }
    let mut calls = running.calls_after_a_moment().await;
    calls.sort_unstable();
    assert_eq!(calls, ["PlayPause", "Previous"]);
    assert!(events.is_empty(), "{:?}", events.try_recv());
}

/// Such as after the backend has hung. By now it might stop what plays.
#[tokio::test]
async fn a_command_older_than_two_seconds_is_dropped() {
    let bus = Bus::start();
    let (commands, events) = bus.deck();
    let running = Running::start(&bus, "one", track("Playing", "Song")).await;
    titled(&events, "Song").await;
    let ago = |ms| Instant::now() - Duration::from_millis(ms);
    commands.send((MediaCmd::Next, ago(2000))).await.unwrap();
    commands
        .send((MediaCmd::Previous, ago(1000)))
        .await
        .unwrap();
    assert_eq!(running.calls_after_a_moment().await, ["Previous"]);
}

#[tokio::test]
async fn the_player_that_started_last_takes_over_and_gives_back() {
    let bus = Bus::start();
    let (commands, events) = bus.deck();
    let first = Running::start(&bus, "one", track("Playing", "First")).await;
    titled(&events, "First").await;
    let second = Running::start(&bus, "two", track("Paused", "Second")).await;
    second.change(|t| t.status = "Playing".to_owned()).await;
    titled(&events, "Second").await;

    second.change(|t| t.status = "Paused".to_owned()).await;
    titled(&events, "First").await;
    first.change(|t| t.status = "Paused".to_owned()).await;
    let state = until(&events, |s| s.is_some_and(|s| !s.playing)).await;
    assert_eq!(state.unwrap().title, "First");

    let now = Instant::now();
    commands.send((MediaCmd::PlayPause, now)).await.unwrap();
    assert_eq!(first.calls_after_a_moment().await, ["PlayPause"]);
    assert!(second.calls_after_a_moment().await.is_empty());
}

#[tokio::test]
async fn untrusted_metadata_is_tolerated() {
    let bus = Bus::start();
    let (_commands, events) = bus.deck();
    let mut odd = track("Playing", "x");
    odd.metadata = HashMap::from([
        ("xesam:title".to_owned(), owned(42_u32)),
        ("xesam:artist".to_owned(), owned("Just one".to_owned())),
        ("mpris:artUrl".to_owned(), owned(true)),
    ]);
    let running = Running::start(&bus, "odd", odd).await;
    let state = titled(&events, "Identity odd").await;
    assert_eq!(state.artist, "Just one");
    assert_eq!(state.cover, None);

    running
        .change(|t| {
            t.metadata
                .insert("xesam:title".to_owned(), owned("ä".repeat(100_000)));
            t.metadata.remove("xesam:artist");
        })
        .await;
    let state = until(&events, |s| s.is_some_and(|s| s.title.starts_with('ä'))).await;
    let state = state.unwrap();
    assert!(state.title.chars().count() <= 500);
    assert_eq!(state.artist, "");
}

#[tokio::test]
async fn playerctld_and_silent_players_do_not_hold_up_the_others() {
    let bus = Bus::start();
    let _copy = Running::start(&bus, "playerctld", track("Playing", "Copy")).await;
    let mut slow = track("Playing", "Slow");
    slow.delay = Duration::from_secs(30);
    let _slow = Running::start(&bus, "slow", slow).await;
    // Owns the name and never answers anything.
    let _mute = bus
        .builder()
        .name("org.mpris.MediaPlayer2.mute")
        .build()
        .await
        .unwrap();
    let begin = Instant::now();
    let (commands, events) = bus.deck();
    let running = Running::start(&bus, "good", track("Paused", "Good")).await;
    titled(&events, "Good").await;
    let now = Instant::now();
    commands.send((MediaCmd::PlayPause, now)).await.unwrap();
    assert_eq!(running.calls_after_a_moment().await, ["PlayPause"]);
    assert!(begin.elapsed() < Duration::from_millis(1500));

    // Nothing of the other two ever shows up.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(events.is_empty(), "{:?}", events.try_recv());
}

/// Players that are still starting own their name before they can answer.
#[tokio::test]
async fn a_player_that_did_not_answer_is_asked_once_more() {
    let bus = Bus::start();
    let (_commands, events) = bus.deck();
    let begin = Instant::now();
    let start = async |name: &str| {
        let root = Root::of(name);
        let reads = root.reads.clone();
        let builder = bus.builder().serve_at(PATH, root);
        let name = format!("org.mpris.MediaPlayer2.{name}");
        (builder.name(name).build().await.unwrap(), reads)
    };
    let (_broken, broken_reads) = start("broken").await;
    let (late, _) = start("late").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let fake = Fake {
        track: track("Playing", "Late"),
        calls: Arc::default(),
    };
    // Without a signal.
    late.object_server().at(PATH, fake).await.unwrap();
    titled(&events, "Late").await;
    assert!(begin.elapsed() >= Duration::from_secs(2));
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(*broken_reads.lock().unwrap(), 2);
}

#[tokio::test]
async fn a_lost_bus_clears_the_display() {
    let mut bus = Bus::start();
    let (_commands, events) = bus.deck();
    let _running = Running::start(&bus, "one", track("Playing", "Song")).await;
    titled(&events, "Song").await;
    bus.daemon.kill().unwrap();
    until(&events, |state| state.is_none()).await;
}
