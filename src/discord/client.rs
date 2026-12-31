//! Keeps the deck connected to Discord and reports what Discord confirms.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, sleep_until};
use tokio::{join, select};

use super::auth::{Failure, Login, TokenEndpoint};
use super::guard::{self, Memory};
use super::rpc::{self, ANSWER_LIMIT, Connection, VOICE_UPDATE};
use super::{DiscordCmd, DiscordState, Input, Voice, VoicePatch, toggle_deaf, toggle_mic};
use crate::backoff::Backoff;
use crate::fl;
use crate::secrets::Store;
use crate::state::{Event, Integration, Link};

/// How long Discord may take to confirm a change, and to say what is the case
/// after it has not.
const CONFIRMATION: Duration = Duration::from_secs(2);

/// How old the confirmed state may get before Discord is asked for it. A
/// Discord that hangs or reloads can keep the socket open and say nothing.
/// Together with [`CONFIRMATION`] this bounds how long the deck can show a
/// microphone as muted that no longer is: about 7 seconds. Only a change under
/// way delays the question, and that is reported as `pending` or `error`.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// A Discord that opens the microphone by itself does so right after the deck
/// has connected. Later it is the user.
const SETTLING: Duration = Duration::from_secs(5);

/// A tap that is older when it arrives has waited behind a hanging backend. It
/// may still silence the microphone, but no longer open anything.
const LATE: Duration = Duration::from_secs(2);

/// Everything outside the deck that the integration depends on.
#[derive(Debug)]
pub struct Services<S> {
    /// Contains Discord's sockets, normally `$XDG_RUNTIME_DIR`.
    pub runtime_dir: PathBuf,
    pub store: S,
    pub endpoint: TokenEndpoint,
}

/// Runs until `inputs` is closed. Does nothing before the first configuration.
/// `voice_file` keeps the last confirmed state across restarts.
pub async fn run<S: Store>(
    services: Services<S>,
    voice_file: PathBuf,
    inputs: Receiver<Input>,
    events: Sender<Event>,
) {
    let (memory, writing) = Memory::open(voice_file);
    join!(serve(services, memory, inputs, events), writing);
}

async fn serve<S: Store>(
    services: Services<S>,
    mut memory: Memory,
    inputs: Receiver<Input>,
    events: Sender<Event>,
) {
    let reporter = Reporter {
        events,
        last: Mutex::new(None),
    };
    let Some(mut inputs) = Inputs::begin(inputs, &reporter).await else {
        return;
    };
    loop {
        let interruption = match inputs.client_id.clone() {
            Some(client_id) => {
                let login = Login::new(client_id, &services.store, &services.endpoint);
                stay_connected(&services, login, &mut memory, &mut inputs, &reporter).await
            }
            None => {
                reporter.link(Link::NeedsLogin);
                inputs.interruption(&reporter).await
            }
        };
        reporter.link(Link::Offline);
        if interruption == Interruption::Closed {
            return;
        }
    }
}

/// Reasons to drop the connection from this side.
#[derive(Debug, PartialEq, Eq)]
enum Interruption {
    /// Another application or another login.
    Restart,
    Closed,
}

enum Request {
    Toggle(DiscordCmd),
    Refresh,
    Interrupt(Interruption),
}

struct Inputs {
    receiver: Receiver<Input>,
    client_id: Option<String>,
}

impl Inputs {
    async fn begin(receiver: Receiver<Input>, reporter: &Reporter) -> Option<Self> {
        loop {
            let client_id = match receiver.recv().await.ok()? {
                Input::Command(..) => continue,
                Input::Refresh => {
                    reporter.anew();
                    continue;
                }
                Input::Configured(client_id) => client_id,
                Input::NewLogin(client_id) => Some(client_id),
            };
            return Some(Self {
                receiver,
                client_id,
            });
        }
    }

    /// Can be cancelled without losing anything.
    async fn next(&mut self) -> Request {
        loop {
            match self.receiver.recv().await {
                Ok(Input::Command(command, at)) => {
                    if at.elapsed() < LATE || silences(command) {
                        return Request::Toggle(command);
                    }
                    tracing::info!("{}", fl!("discord-tap-too-late"));
                }
                Ok(Input::Refresh) => return Request::Refresh,
                Ok(Input::Configured(client_id)) if client_id == self.client_id => {}
                Ok(Input::Configured(client_id)) => {
                    self.client_id = client_id;
                    return Request::Interrupt(Interruption::Restart);
                }
                Ok(Input::NewLogin(client_id)) => {
                    self.client_id = Some(client_id);
                    return Request::Interrupt(Interruption::Restart);
                }
                Err(_) => return Request::Interrupt(Interruption::Closed),
            }
        }
    }

    /// For the time without a connection: commands are dropped, because by the
    /// time they could be sent, nobody expects them any more.
    async fn interruption(&mut self, reporter: &Reporter) -> Interruption {
        loop {
            match self.next().await {
                Request::Interrupt(interruption) => return interruption,
                Request::Refresh => reporter.repeat(),
                Request::Toggle(_) => {}
            }
        }
    }
}

fn silences(command: DiscordCmd) -> bool {
    match command {
        DiscordCmd::ToggleMic { seen } => !seen.mic_silent(),
        DiscordCmd::ToggleDeaf { seen } => !seen.deaf,
    }
}

struct Reporter {
    events: Sender<Event>,
    /// Never locked across an `await`.
    last: Mutex<Option<DiscordState>>,
}

impl Reporter {
    fn report(&self, state: DiscordState) {
        let before = self.last().replace(state);
        if before == Some(state) {
            return;
        }
        if before.map(|before| (before.link, before.voice)) != Some((state.link, state.voice)) {
            log(state);
        }
        self.send(Event::Discord(state));
    }

    /// The next report comes in any case.
    fn anew(&self) {
        self.send(Event::Anew(Integration::Discord));
        *self.last() = None;
    }

    /// Without a connection the link is all there is to say, and it is known.
    fn repeat(&self) {
        let last = *self.last();
        self.anew();
        if let Some(state) = last {
            self.report(state);
        }
    }

    fn last(&self) -> MutexGuard<'_, Option<DiscordState>> {
        // Also reached while a panic unwinds.
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, event: Event) {
        // The channel is unbounded; nobody listening means the deck is closing.
        let _ = self.events.try_send(event);
    }

    /// For everything but a working connection.
    fn link(&self, link: Link) {
        self.report(DiscordState::unknown(link));
    }
}

/// Names nobody and no channel.
fn log(state: DiscordState) {
    let link = match state.link {
        Link::Offline => fl!("discord-log-offline"),
        Link::Connecting => fl!("discord-log-connecting"),
        Link::Online => fl!("discord-log-online"),
        Link::NeedsLogin => fl!("discord-log-needs-login"),
    };
    let mute = state.voice.map(|voice| voice.mute);
    let deaf = state.voice.map(|voice| voice.deaf);
    tracing::info!(mute, deaf, "{link}");
}

/// If the integration breaks down, no state may stay on the deck.
impl Drop for Reporter {
    fn drop(&mut self) {
        self.link(Link::Offline);
    }
}

async fn stay_connected<S: Store>(
    services: &Services<S>,
    mut login: Login<'_, S>,
    memory: &mut Memory,
    inputs: &mut Inputs,
    reporter: &Reporter,
) -> Interruption {
    let mut backoff = Backoff::new();
    // Discord may stay closed for hours; the same reason is logged only once.
    let mut logged = None;
    loop {
        let established = select! {
            biased;
            interruption = inputs.interruption(reporter) => return interruption,
            established = establish(services, &mut login, reporter) => established,
        };
        let failure = match established {
            Ok((connection, voice)) => {
                tracing::info!("{}", fl!("discord-log-connected"));
                backoff.reset();
                logged = None;
                let session = Session::new(connection, voice, memory);
                match session.run(inputs, reporter).await {
                    End::Interrupted(interruption) => return interruption,
                    End::Lost(error) if error.is_revoked() => match login.rejected(&error) {
                        Ok(()) => error.into(),
                        Err(failure) => failure,
                    },
                    End::Lost(error) => error.into(),
                }
            }
            Err(failure) => failure,
        };
        let (reason, delay) = match failure {
            Failure::NeedsLogin(reason) => {
                reporter.link(Link::NeedsLogin);
                (reason, None)
            }
            Failure::Retry { reason, after } => {
                reporter.link(Link::Offline);
                let delay = backoff.next().max(after.unwrap_or_default());
                (reason, Some(delay))
            }
        };
        if logged.as_ref() != Some(&reason) {
            tracing::warn!("{reason}");
            logged = Some(reason);
        }
        let Some(delay) = delay else {
            return inputs.interruption(reporter).await;
        };
        select! {
            biased;
            interruption = inputs.interruption(reporter) => return interruption,
            () = sleep(delay) => {}
        }
    }
}

/// A connection that is ready for use, with the state Discord is in. Nothing
/// has reported that state yet and nothing has been changed.
async fn establish<S: Store>(
    services: &Services<S>,
    login: &mut Login<'_, S>,
    reporter: &Reporter,
) -> Result<(Connection, Voice), Failure> {
    let mut connection = sign_in(services, login, reporter).await?;
    let subscribe = json!({ "cmd": "SUBSCRIBE", "evt": VOICE_UPDATE, "args": {} });
    connection.call(subscribe, ANSWER_LIMIT).await?;
    // Only after subscribing, so that no change in between goes unnoticed.
    let voice = connection.voice().await?;
    Ok((connection, voice))
}

async fn sign_in<S: Store>(
    services: &Services<S>,
    login: &mut Login<'_, S>,
    reporter: &Reporter,
) -> Result<Connection, Failure> {
    // Every further round has other tokens: renewed ones, which the login does
    // only once in a row, or those of a new login from the keyring.
    loop {
        let access = login.access().await?;
        let mut connection = Connection::open(&services.runtime_dir).await?;
        reporter.link(Link::Connecting);
        connection.handshake(login.client_id()).await?;
        match connection.authenticate(&access).await {
            Ok(()) => {
                login.accepted();
                return Ok(connection);
            }
            Err(error) if error.is_revoked() || matches!(error, rpc::Error::Refused { .. }) => {
                login.rejected(&error)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

enum End {
    Interrupted(Interruption),
    Lost(rpc::Error),
}

/// A working connection. Its state changes only with what Discord says.
struct Session<'a> {
    connection: Connection,
    memory: &'a mut Memory,
    /// `None` while the last message leaves open whether the microphone is
    /// silent.
    voice: Option<Voice>,
    pending: Option<Pending>,
    reading: Option<Reading>,
    error: bool,
    /// When Discord last gave the complete state. Other messages, such as
    /// pings, say nothing about the microphone and do not count.
    confirmed: Instant,
    /// The microphone was silent when Discord last said anything about it.
    silent: bool,
    /// The deck has asked for silence on its own and not seen it yet. Until
    /// then an open microphone is not remembered as what the user wanted.
    owed: bool,
    /// Until then the deck takes back an opening that nobody has asked for.
    /// `None` once it has done so, or once the user has used the deck.
    settling: Option<Instant>,
}

struct Pending {
    patch: VoicePatch,
    until: Instant,
}

/// A question for the voice settings that has not been answered yet.
struct Reading {
    nonce: String,
    until: Instant,
}

impl<'a> Session<'a> {
    /// `voice` is the first state. Asks for silence if there has to be some.
    fn new(connection: Connection, voice: Voice, memory: &'a mut Memory) -> Self {
        let now = Instant::now();
        let restoration = guard::on_connect(memory.last(), voice);
        let mut session = Self {
            connection,
            memory,
            voice: Some(voice),
            pending: None,
            reading: None,
            error: false,
            confirmed: now,
            silent: voice.mic_silent(),
            owed: restoration.is_some(),
            settling: Some(now + SETTLING),
        };
        if let Some(patch) = restoration {
            tracing::info!("{}", fl!("discord-mute-restored"));
            session.set(patch, &fl!("discord-sent-restoration"));
            return session;
        }
        session.memory.keep(voice);
        if let Some(patch) = guard::affirm(voice) {
            session.set(patch, &fl!("discord-sent-affirmation"));
            // Discord has just reported this state: nothing to wait for.
            session.pending = None;
        }
        session
    }

    async fn run(mut self, inputs: &mut Inputs, reporter: &Reporter) -> End {
        loop {
            reporter.report(self.state());
            let deadlines = [
                self.reading.as_ref().map(|reading| reading.until),
                self.pending.as_ref().map(|pending| pending.until),
            ];
            let deadline = deadlines
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(self.confirmed + HEARTBEAT);
            let result = select! {
                // A command has to act on the latest news from Discord.
                biased;
                message = self.connection.receive() => {
                    message.and_then(|message| self.handle(&message))
                }
                () = sleep_until(deadline) => {
                    self.expire()
                }
                request = inputs.next() => match request {
                    Request::Toggle(command) => {
                        self.toggle(command);
                        Ok(())
                    }
                    Request::Refresh => {
                        reporter.anew();
                        // Not shown again before Discord has repeated it.
                        self.voice = None;
                        self.read();
                        Ok(())
                    }
                    Request::Interrupt(interruption) => return End::Interrupted(interruption),
                },
            };
            if let Err(error) = result {
                return End::Lost(error);
            }
        }
    }

    fn state(&self) -> DiscordState {
        DiscordState {
            link: match self.voice {
                Some(_) => Link::Online,
                None => Link::Connecting,
            },
            voice: self.voice,
            pending: self.pending.is_some(),
            error: self.error,
        }
    }

    fn toggle(&mut self, command: DiscordCmd) {
        let Some(voice) = self.voice else { return };
        if self.pending.is_some() {
            return;
        }
        let (seen, patch) = match command {
            DiscordCmd::ToggleMic { seen } => (seen, toggle_mic(seen)),
            DiscordCmd::ToggleDeaf { seen } => (seen, toggle_deaf(seen)),
        };
        if seen != voice {
            tracing::info!("{}", fl!("discord-tap-outdated"));
            return;
        }
        // From here on the user decides.
        self.settling = None;
        self.owed = false;
        self.set(patch, &fl!("discord-sent-tap"));
    }

    fn set(&mut self, patch: VoicePatch, message: &str) {
        let VoicePatch { mute, deaf } = patch;
        tracing::info!(mute, deaf, "{message}");
        let mut args = json!({});
        if let Some(mute) = patch.mute {
            args["mute"] = mute.into();
        }
        if let Some(deaf) = patch.deaf {
            args["deaf"] = deaf.into();
        }
        self.connection
            .send(json!({ "cmd": "SET_VOICE_SETTINGS", "args": args }));
        self.pending = Some(Pending {
            patch,
            until: Instant::now() + CONFIRMATION,
        });
    }

    fn handle(&mut self, message: &Value) -> Result<(), rpc::Error> {
        let answers_reading = self
            .reading
            .as_ref()
            .is_some_and(|reading| message["nonce"] == *reading.nonce);
        if let Err(refusal) = rpc::refusal(message) {
            if answers_reading {
                return Err(refusal);
            }
            // A refused change simply remains unconfirmed.
            tracing::warn!("{refusal}");
            return Ok(());
        }
        let update = message["evt"] == VOICE_UPDATE;
        let answer =
            message["cmd"] == "GET_VOICE_SETTINGS" || message["cmd"] == "SET_VOICE_SETTINGS";
        if !update && !answer {
            return Ok(());
        }
        let said = rpc::settings(&message["data"]);
        if answers_reading {
            if said.mute.is_none() || said.deaf.is_none() {
                return Err(rpc::Error::Unreadable);
            }
            self.reading = None;
        }
        self.confirm(said);
        Ok(())
    }

    fn confirm(&mut self, said: VoicePatch) {
        self.pending.take_if(|pending| fulfils(said, pending.patch));
        match (said.mute, said.deaf) {
            (Some(mute), Some(deaf)) => {
                let voice = Voice { mute, deaf };
                self.voice = Some(voice);
                self.error = false;
                self.confirmed = Instant::now();
                self.protect();
                if !self.owed {
                    self.memory.keep(voice);
                }
            }
            (mute, deaf) => {
                // What is missing may have changed as well. Until that is
                // known, only a silence that Discord has just confirmed counts.
                self.voice = self
                    .voice
                    .map(|voice| Voice {
                        mute: mute.unwrap_or(voice.mute),
                        deaf: deaf.unwrap_or(voice.deaf),
                    })
                    .filter(|voice| {
                        !voice.mic_silent() || mute == Some(true) || deaf == Some(true)
                    });
                self.protect();
                self.read();
            }
        }
    }

    /// Compares what Discord has just said with what it has said before.
    fn protect(&mut self) {
        let Some(voice) = self.voice else { return };
        if voice.mic_silent() {
            self.owed = false;
        } else if (self.silent || self.owed)
            && self.pending.is_none()
            && let Some(until) = self.settling.take()
            && Instant::now() < until
        {
            tracing::warn!("{}", fl!("discord-mute-protected"));
            self.owed = true;
            let patch = VoicePatch {
                mute: Some(true),
                deaf: None,
            };
            self.set(patch, &fl!("discord-sent-protection"));
        }
        self.silent = voice.mic_silent();
    }

    /// A deadline has passed.
    fn expire(&mut self) -> Result<(), rpc::Error> {
        let now = Instant::now();
        if self
            .reading
            .as_ref()
            .is_some_and(|reading| reading.until <= now)
        {
            return Err(rpc::Error::NoAnswer);
        }
        if self
            .pending
            .take_if(|pending| pending.until <= now)
            .is_some()
        {
            tracing::warn!("{}", fl!("discord-change-unconfirmed"));
            self.error = true;
            self.read();
        }
        if self.pending.is_none() && self.confirmed + HEARTBEAT <= now {
            self.read();
        }
        Ok(())
    }

    /// Asks for the voice settings unless an answer is already due.
    fn read(&mut self) {
        if self.reading.is_none() {
            let request = json!({ "cmd": "GET_VOICE_SETTINGS", "args": {} });
            self.reading = Some(Reading {
                nonce: self.connection.send(request),
                until: Instant::now() + CONFIRMATION,
            });
        }
    }
}

fn fulfils(said: VoicePatch, wanted: VoicePatch) -> bool {
    let matches = |said: Option<bool>, wanted: Option<bool>| wanted.is_none() || said == wanted;
    matches(said.mute, wanted.mute) && matches(said.deaf, wanted.deaf)
}
