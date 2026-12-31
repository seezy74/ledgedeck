//! The desktop's media players, followed over MPRIS. Everything a player says
//! is untrusted, and no player may hold up another one.

use std::collections::HashMap;
use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use tokio::sync::{Notify, mpsc};
use tokio::task::AbortHandle;
use tokio::time::{Instant, timeout};
use zbus::export::ordered_stream::OrderedStreamExt;
use zbus::message::{Message, Type};
use zbus::{Connection, MatchRule, MessageStream, connection};
use zbus::{OwnedVariant, Variant};

use crate::backoff::Backoff;
use crate::fl;
use crate::state::{Event, LATE};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
/// Only repeats what another player says.
const PROXY: &str = "org.mpris.MediaPlayer2.playerctld";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const CALL_LIMIT: Duration = Duration::from_secs(2);
/// After that a player that has not answered is asked once more.
const RETRY: Duration = Duration::from_secs(2);
/// Signals that may wait while the loop is busy.
const QUEUE: NonZeroUsize = NonZeroUsize::new(256).expect("not zero");
/// Characters kept of a text; the screen has room for far fewer.
const TEXT_LIMIT: usize = 300;
/// Bytes of a cover's address. Some players put the whole picture in there.
const URL_LIMIT: usize = 4096;

/// What the deck shows of the active player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub cover: Option<PathBuf>,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub can_prev: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Previous,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    #[default]
    Stopped,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Player {
    /// The bus name.
    pub name: String,
    pub identity: String,
    pub status: Status,
    pub title: String,
    pub artist: String,
    pub art_url: String,
    pub can_control: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_prev: bool,
    /// When it last began to play, in order of happening; 0 is never.
    pub started: u64,
    /// When it was last the active player; 0 is never.
    pub active: u64,
}

impl Player {
    /// A stopped player that names nothing is as good as none.
    fn is_present(&self) -> bool {
        self.status != Status::Stopped
            || [&self.title, &self.artist, &self.art_url]
                .iter()
                .any(|text| !text.is_empty())
    }

    fn supports(&self, command: MediaCmd) -> bool {
        self.can_control
            && match command {
                MediaCmd::PlayPause if self.status == Status::Playing => self.can_pause,
                MediaCmd::PlayPause => self.can_play,
                MediaCmd::Next => self.can_next,
                MediaCmd::Previous => self.can_prev,
            }
    }

    fn state(&self) -> MediaState {
        let title = [&self.title, &self.identity]
            .into_iter()
            .find(|text| !text.is_empty())
            .cloned()
            .unwrap_or_else(|| clean(self.name.trim_start_matches(PREFIX)));
        MediaState {
            title,
            artist: self.artist.clone(),
            cover: cover_path(&self.art_url),
            playing: self.status == Status::Playing,
            can_play_pause: self.supports(MediaCmd::PlayPause),
            can_next: self.supports(MediaCmd::Next),
            can_prev: self.supports(MediaCmd::Previous),
        }
    }

    /// Takes over the properties of the player interface. Missing ones and
    /// those of a wrong type count as empty.
    fn read(&mut self, properties: &HashMap<String, OwnedVariant>) {
        let get = |name: &str| properties.get(name).map(|value| plain(value));
        let flag = |name| matches!(get(name), Some(Variant::Bool(true)));
        self.status = match get("PlaybackStatus").and_then(text) {
            Some("Playing") => Status::Playing,
            Some("Paused") => Status::Paused,
            _ => Status::Stopped,
        };
        self.can_control = flag("CanControl");
        self.can_play = flag("CanPlay");
        self.can_pause = flag("CanPause");
        self.can_next = flag("CanGoNext");
        self.can_prev = flag("CanGoPrevious");

        (self.title, self.artist, self.art_url) = Default::default();
        let Some(Variant::Dict(metadata)) = get("Metadata") else {
            return;
        };
        for (key, value) in metadata.iter() {
            let Some(key) = text(plain(key)) else {
                continue;
            };
            let value = plain(value);
            match key {
                "xesam:title" => self.title = text(value).map(clean).unwrap_or_default(),
                "xesam:artist" => self.artist = artists(value),
                "mpris:artUrl" => {
                    let url = text(value).filter(|url| url.len() <= URL_LIMIT);
                    self.art_url = url.unwrap_or_default().to_owned();
                }
                _ => {}
            }
        }
    }
}

/// Without the variant around it.
fn plain<'a, 'v>(mut value: &'a Variant<'v>) -> &'a Variant<'v> {
    while let Variant::Variant(inner) = value {
        value = inner;
    }
    value
}

fn text<'a>(value: &'a Variant<'_>) -> Option<&'a str> {
    match value {
        Variant::Str(text) => Some(text.as_str()),
        _ => None,
    }
}

/// A list according to the specification, a single text for some players.
fn artists(value: &Variant<'_>) -> String {
    let Variant::Array(list) = value else {
        return text(value).map(clean).unwrap_or_default();
    };
    let names: Vec<String> = list
        .iter()
        .filter_map(|name| text(plain(name)))
        .map(clean)
        .filter(|name| !name.is_empty())
        // More than fit into a text of the limit.
        .take(TEXT_LIMIT)
        .collect();
    clean(&names.join(", "))
}

/// One line of limited length, without control characters or anything that
/// turns the writing direction around.
fn clean(text: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || c.is_whitespace()
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let mut result = String::new();
    let words = text.split(odd).filter(|word| !word.is_empty());
    let mut room = TEXT_LIMIT;
    for word in words {
        if !result.is_empty() {
            if room < 2 {
                break;
            }
            result.push(' ');
            room -= 1;
        }
        for c in word.chars().take(room) {
            result.push(c);
            room -= 1;
        }
        if room == 0 {
            break;
        }
    }
    result
}

/// The local file a `file://` URL names; the deck loads nothing else.
pub fn cover_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.bytes();
    while let Some(byte) = rest.next() {
        let byte = if byte == b'%' {
            let mut digit = || char::from(rest.next()?).to_digit(16);
            (digit()? * 16 + digit()?) as u8
        } else {
            byte
        };
        if byte == 0 {
            return None;
        }
        bytes.push(byte);
    }
    Some(OsString::from_vec(bytes).into())
}

/// The player the deck shows and controls: a playing one, the latest to start
/// if there are several, and otherwise the one that was active last.
pub fn pick(players: &[Player]) -> Option<&Player> {
    players
        .iter()
        .filter(|player| player.is_present())
        .max_by_key(|player| {
            let playing = player.status == Status::Playing;
            let since = if playing {
                player.started
            } else {
                player.active
            };
            (playing, since)
        })
}

/// Follows the players until the commands end. `bus` is the address of a
/// message bus, the session bus if there is none. The commands come with the
/// moment of the tap.
pub async fn run(
    bus: Option<String>,
    commands: Receiver<(MediaCmd, Instant)>,
    events: Sender<Event>,
) {
    let mut backoff = Backoff::new();
    let mut shown = None;
    let mut logged = false;
    loop {
        match Session::open(bus.as_deref()).await {
            Ok(session) => {
                backoff.reset();
                logged = false;
                if session.run(&commands, &events, &mut shown).await == End::Closed {
                    return;
                }
                tracing::warn!("{}", fl!("media-bus-lost"));
            }
            Err(error) if !logged => {
                let error = error.to_string();
                tracing::warn!("{}", fl!("media-not-shown", error = error));
                logged = true;
            }
            Err(_) => {}
        }
        publish(None, &events, &mut shown);

        // Commands without a connection are dropped.
        let wait = tokio::time::sleep(backoff.next());
        tokio::pin!(wait);
        loop {
            tokio::select! {
                () = &mut wait => break,
                command = commands.recv() => if command.is_err() {
                    return;
                },
            }
        }
    }
}

fn publish(state: Option<MediaState>, events: &Sender<Event>, shown: &mut Option<MediaState>) {
    if *shown != state {
        shown.clone_from(&state);
        // Nobody listening means the deck is closing.
        let _ = events.try_send(Event::Media(state));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum End {
    /// No more commands will come.
    Closed,
    Lost,
}

/// What the tasks that ask the bus report back.
enum Update {
    Names(Vec<String>),
    Loaded {
        name: String,
        id: u64,
        owner: Option<String>,
        identity: Option<String>,
        properties: HashMap<String, OwnedVariant>,
    },
}

/// The task that reads one player.
struct Follower {
    id: u64,
    /// The unique name its signals come from, once known.
    owner: Option<String>,
    refresh: Arc<Notify>,
    task: AbortHandle,
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Session {
    connection: Connection,
    owners: MessageStream,
    changes: MessageStream,
    updates: mpsc::UnboundedSender<Update>,
    answers: mpsc::UnboundedReceiver<Update>,
    followers: HashMap<String, Follower>,
    /// Those that have answered.
    players: Vec<Player>,
    /// Numbers followers and orders what happens to the players.
    sequence: u64,
}

impl Session {
    async fn open(bus: Option<&str>) -> zbus::Result<Self> {
        let builder = match bus {
            Some(address) => connection::Builder::address(address),
            None => connection::Builder::session(),
        };
        let connect = async {
            let connection = builder.method_timeout(CALL_LIMIT).build().await?;
            let owners = MatchRule::builder()
                .msg_type(Type::Signal)
                .sender(DBUS)
                .interface(DBUS)
                .member("NameOwnerChanged")
                .arg0ns(ROOT)
                .build()?;
            let changes = MatchRule::builder()
                .msg_type(Type::Signal)
                .interface(PROPERTIES)
                .member("PropertiesChanged")
                .path(PATH)
                .build()?;
            let queue = Some(QUEUE);
            let owners = MessageStream::for_match_rule(owners, &connection, queue).await?;
            let changes = MessageStream::for_match_rule(changes, &connection, queue).await?;
            zbus::Result::Ok((connection, owners, changes))
        };
        let (connection, owners, changes) = timeout(CALL_LIMIT, connect)
            .await
            .map_err(|_| zbus::Error::Failure(fl!("timed-out")))??;
        let (updates, answers) = mpsc::unbounded_channel();

        // Asked after subscribing, so that no player slips through.
        let (bus, sender) = (connection.clone(), updates.clone());
        tokio::spawn(async move {
            let names = bus
                .call_method(Some(DBUS), DBUS_PATH, Some(DBUS), "ListNames", &())
                .await
                .and_then(|reply| reply.body().deserialize::<Vec<String>>());
            match names {
                Ok(names) => drop(sender.send(Update::Names(names))),
                Err(error) => {
                    let error = error.to_string();
                    tracing::warn!("{}", fl!("media-no-players", error = error));
                }
            }
        });
        Ok(Self {
            connection,
            owners,
            changes,
            updates,
            answers,
            followers: HashMap::new(),
            players: Vec::new(),
            sequence: 0,
        })
    }

    async fn run(
        mut self,
        commands: &Receiver<(MediaCmd, Instant)>,
        events: &Sender<Event>,
        shown: &mut Option<MediaState>,
    ) -> End {
        loop {
            tokio::select! {
                // Answers first: they tell whose the signals are.
                biased;
                Some(update) = self.answers.recv() => self.update(update),
                message = self.owners.next() => match message {
                    Some(Ok(message)) => self.owner_changed(&message),
                    _ => return End::Lost,
                },
                message = self.changes.next() => match message {
                    Some(Ok(message)) => self.properties_changed(&message),
                    _ => return End::Lost,
                },
                command = commands.recv() => match command {
                    Ok((command, at)) if at.elapsed() < LATE => self.control(command),
                    Ok(_) => tracing::info!("{}", fl!("media-key-too-late")),
                    Err(_) => return End::Closed,
                },
            }
            publish(self.settle(), events, shown);
        }
    }

    fn next_number(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    /// Notes which player is the active one now.
    fn settle(&mut self) -> Option<MediaState> {
        let name = pick(&self.players)?.name.clone();
        let number = self.next_number();
        let player = self.players.iter_mut().find(|p| p.name == name)?;
        player.active = number;
        Some(player.state())
    }

    fn update(&mut self, update: Update) {
        match update {
            Update::Names(names) => {
                for name in names {
                    if is_player(&name) && !self.followers.contains_key(&name) {
                        self.follow(name, None);
                    }
                }
            }
            Update::Loaded {
                name,
                id,
                owner,
                identity,
                properties,
            } => {
                let Some(follower) = self.followers.get_mut(&name) else {
                    return;
                };
                // An answer from before the name changed hands.
                if follower.id != id {
                    return;
                }
                follower.owner = owner;
                let known = self.players.iter().position(|p| p.name == name);
                let index = known.unwrap_or_else(|| {
                    self.players.push(Player {
                        name,
                        ..Player::default()
                    });
                    self.players.len() - 1
                });
                let number = self.next_number();
                let player = &mut self.players[index];
                let was_playing = player.status == Status::Playing;
                player.read(&properties);
                if let Some(identity) = identity {
                    player.identity = identity;
                }
                if player.status == Status::Playing && !was_playing {
                    player.started = number;
                }
            }
        }
    }

    fn follow(&mut self, name: String, owner: Option<String>) {
        let id = self.next_number();
        let refresh = Arc::new(Notify::new());
        let task = tokio::spawn(follow(
            self.connection.clone(),
            name.clone(),
            id,
            refresh.clone(),
            self.updates.clone(),
        ))
        .abort_handle();
        let follower = Follower {
            id,
            owner,
            refresh,
            task,
        };
        self.followers.insert(name, follower);
    }

    fn owner_changed(&mut self, message: &Message) {
        let Ok((name, _, owner)) = message.body().deserialize::<(String, String, String)>() else {
            return;
        };
        if !is_player(&name) {
            return;
        }
        self.followers.remove(&name);
        self.players.retain(|player| player.name != name);
        if !owner.is_empty() {
            self.follow(name, Some(owner));
        }
    }

    /// The signal only says that something is new; the player is asked again,
    /// and several signals in a row share one question.
    fn properties_changed(&mut self, message: &Message) {
        let header = message.header();
        let Some(sender) = header.sender() else {
            return;
        };
        let from = |owner: &Option<String>| owner.as_deref() == Some(sender.as_str());
        let known = self.followers.values().any(|f| from(&f.owner));
        for follower in self.followers.values() {
            // An unknown sender may be a player that has not answered yet.
            if from(&follower.owner) || (!known && follower.owner.is_none()) {
                follower.refresh.notify_one();
            }
        }
    }

    fn control(&self, command: MediaCmd) {
        let Some(player) = pick(&self.players).filter(|p| p.supports(command)) else {
            return;
        };
        let method = match command {
            MediaCmd::PlayPause => "PlayPause",
            MediaCmd::Next => "Next",
            MediaCmd::Previous => "Previous",
        };
        let (connection, name) = (self.connection.clone(), player.name.clone());
        // The answer may take long; the player's signal shows what happened.
        tokio::spawn(async move {
            let call = connection
                .call_method(Some(name.as_str()), PATH, Some(PLAYER), method, &())
                .await;
            if let Err(error) = call {
                let error = error.to_string();
                tracing::warn!(
                    "{}",
                    fl!(
                        "media-call-failed",
                        player = name,
                        method = method,
                        error = error
                    )
                );
            }
        });
    }
}

fn is_player(name: &str) -> bool {
    name.starts_with(PREFIX) && name != PROXY
}

/// Reads one player, again after every notification and once after a failure.
async fn follow(
    connection: Connection,
    name: String,
    id: u64,
    refresh: Arc<Notify>,
    updates: mpsc::UnboundedSender<Update>,
) {
    let mut retried = false;
    loop {
        let (root, player) = tokio::join!(
            properties(&connection, &name, ROOT),
            properties(&connection, &name, PLAYER)
        );
        match player {
            Ok((owner, properties)) => {
                let identity = root.ok().and_then(|(_, root)| {
                    let value = root.get("Identity")?;
                    text(plain(value)).map(clean)
                });
                let update = Update::Loaded {
                    name: name.clone(),
                    id,
                    owner,
                    identity,
                    properties,
                };
                if updates.send(update).is_err() {
                    return;
                }
            }
            Err(error) => {
                let error = error.to_string();
                tracing::debug!(
                    "{}",
                    fl!("media-player-silent", player = &name, error = error)
                );
                if !retried {
                    // A notification is a question of its own.
                    retried = timeout(RETRY, refresh.notified()).await.is_err();
                    continue;
                }
            }
        }
        refresh.notified().await;
        retried = false;
    }
}

/// All properties of one interface, and who has answered.
async fn properties(
    connection: &Connection,
    name: &str,
    interface: &str,
) -> zbus::Result<(Option<String>, HashMap<String, OwnedVariant>)> {
    let reply = connection
        .call_method(Some(name), PATH, Some(PROPERTIES), "GetAll", &(interface,))
        .await?;
    let sender = reply.header().sender().map(ToString::to_string);
    Ok((sender, reply.body().deserialize()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_become_one_limited_line() {
        assert_eq!(clean(" a\r\nb\t\u{0}c\u{2028}d\u{202e}e  "), "a b c d e");
        assert_eq!(clean(&"ü".repeat(10_000)).chars().count(), TEXT_LIMIT);
        assert_eq!(clean(&"a ".repeat(10_000)).chars().count(), TEXT_LIMIT - 1);
        assert_eq!(clean("\n"), "");
    }

    #[test]
    fn an_endless_cover_address_is_none() {
        let url = |length: usize| format!("file:///{}", "a".repeat(length - 8));
        for (length, kept) in [(4096, true), (4097, false)] {
            let metadata = HashMap::from([("mpris:artUrl", Variant::from(url(length)))]);
            let metadata = OwnedVariant::try_from(Variant::from(metadata)).unwrap();
            let mut player = Player::default();
            player.read(&HashMap::from([("Metadata".to_owned(), metadata)]));
            assert_eq!(!player.art_url.is_empty(), kept, "{length}");
        }
    }

    #[test]
    fn a_button_needs_the_players_support() {
        let mut player = Player {
            status: Status::Playing,
            can_control: true,
            can_play: true,
            can_next: true,
            ..Player::default()
        };
        assert!(!player.supports(MediaCmd::PlayPause), "cannot pause");
        assert!(player.supports(MediaCmd::Next));
        assert!(!player.supports(MediaCmd::Previous));
        player.status = Status::Paused;
        assert!(player.supports(MediaCmd::PlayPause));
        player.can_control = false;
        assert!(!player.supports(MediaCmd::Next));
    }
}
