//! Keeps the deck connected to Home Assistant and reports what it confirms.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use reqwest::Url;
use serde_json::{Value, json};
use tokio::select;
use tokio::time::{Instant, sleep, sleep_until};

use super::connection::{Connection, Error, refusal};
use super::login::Login;
use super::protocol::{Call, States, brief_address, is_entity_id, websocket_url};
use super::{EntityState, HassCmd, Input, Kind, Throttle, entities};
use crate::backoff::Backoff;
use crate::config::Home;
use crate::fl;
use crate::secrets::Store;
use crate::state::{Event, Integration, Link, NoLogin};

/// How long the connection may be quiet before it is tested, and how long the
/// answer may take.
const QUIET: Duration = Duration::from_secs(10);
const PONG: Duration = Duration::from_secs(5);

/// A connection that has lasted this long counts as a good one. Before that,
/// neither the pauses nor the log start over.
const HEALTHY: Duration = Duration::from_secs(30);

/// How often a login for another address is looked at again. The setup has perhaps
/// taken it back, and nobody says so.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// At most five commands per second for each light.
const DIM_INTERVAL: Duration = Duration::from_millis(200);

/// A command that is older when it arrives has waited behind a hanging backend,
/// and nobody expects it any more.
const LATE: Duration = Duration::from_secs(2);

/// Runs until `inputs` is closed. Does nothing before the first configuration.
pub async fn run<S: Store>(store: S, inputs: Receiver<Input>, events: Sender<Event>) {
    let mut reporter = Reporter {
        events,
        link: None,
        entities: HashMap::new(),
    };
    let Some(mut inputs) = Inputs::begin(inputs, &mut reporter).await else {
        return;
    };
    let mut obstacle = None;
    loop {
        let interruption = match (inputs.target(), &obstacle) {
            (None, _) => {
                reporter.link(Link::Offline);
                inputs.interruption().await
            }
            (Some(_), Some(Obstacle::Rejected)) => {
                reporter.link(Link::NeedsLogin);
                inputs.interruption().await
            }
            (Some(_), Some(Obstacle::Missing)) => {
                reporter.no_login(NoLogin::Missing);
                inputs.interruption().await
            }
            (Some(target), Some(Obstacle::OtherAddress(url))) if target.url == *url => {
                reporter.no_login(NoLogin::OtherAddress);
                select! {
                    biased;
                    interruption = inputs.interruption() => interruption,
                    () = until_replaced(&store, url) => {
                        obstacle = None;
                        continue;
                    }
                }
            }
            (Some(target), _) => {
                match stay_connected(&store, &target, &mut inputs, &mut reporter).await {
                    End::Obstacle(new) => {
                        obstacle = Some(new);
                        continue;
                    }
                    End::Interrupted(interruption) => {
                        obstacle = None;
                        reporter.link(Link::Offline);
                        interruption
                    }
                }
            }
        };
        match interruption {
            Interruption::Reconfigured => {}
            Interruption::NewLogin => obstacle = None,
            // A new connection brings everything that is to be reported.
            Interruption::Refresh => reporter.anew(),
            Interruption::Closed => return,
        }
    }
}

/// Why there is no attempt although there is an address.
#[derive(Debug)]
enum Obstacle {
    /// Home Assistant does not want the token. Lasts until the setup has been run,
    /// whatever else changes: too many attempts can get this computer banned.
    Rejected,
    Missing,
    /// The token belongs to another address than this one, which has not heard of it.
    /// So the right one may be tried as soon as it is back.
    OtherAddress(Url),
}

/// Returns once the login may be for this address after all.
async fn until_replaced<S: Store>(store: &S, url: &Url) {
    loop {
        sleep(LOOK_AGAIN).await;
        if let Ok(login) = Login::read(store).await
            && login.is_none_or(|login| login.for_address(url).is_some())
        {
            return;
        }
    }
}

/// Reasons to drop the connection from this side.
#[derive(Debug, PartialEq, Eq)]
enum Interruption {
    Reconfigured,
    NewLogin,
    Refresh,
    Closed,
}

enum Request {
    Command(HassCmd),
    Interrupt(Interruption),
}

struct Inputs {
    receiver: Receiver<Input>,
    home: Option<Home>,
}

/// Where to connect to and what for.
struct Target {
    url: Url,
    /// For the user.
    address: String,
    entities: Vec<(Kind, String)>,
}

impl Inputs {
    async fn begin(receiver: Receiver<Input>, reporter: &mut Reporter) -> Option<Self> {
        let mut inputs = Self {
            receiver,
            home: None,
        };
        loop {
            match inputs.receiver.recv().await.ok()? {
                Input::Command(..) => continue,
                Input::Refresh => {
                    reporter.anew();
                    continue;
                }
                Input::Configured(home) => inputs.home = home,
                Input::NewLogin(url) => inputs.move_to(url),
            }
            return Some(inputs);
        }
    }

    /// `None` as long as there is no address.
    fn target(&self) -> Option<Target> {
        let home = self.home.as_ref()?;
        // The configuration contains no other addresses.
        let address = home.url.as_ref()?;
        Some(Target {
            url: websocket_url(address).ok()?,
            address: brief_address(address).ok()?,
            entities: entities(home),
        })
    }

    fn move_to(&mut self, url: String) {
        self.home.get_or_insert_default().url = Some(url);
    }

    /// Can be cancelled without losing anything.
    async fn next(&mut self) -> Request {
        loop {
            match self.receiver.recv().await {
                Ok(Input::Command(command, at)) => {
                    if at.elapsed() < LATE {
                        return Request::Command(command);
                    }
                    tracing::info!("{}", fl!("hass-command-too-late"));
                }
                Ok(Input::Refresh) => return Request::Interrupt(Interruption::Refresh),
                Ok(Input::Configured(home)) => {
                    let same = purpose(home.as_ref()) == purpose(self.home.as_ref());
                    self.home = home;
                    if !same {
                        return Request::Interrupt(Interruption::Reconfigured);
                    }
                }
                Ok(Input::NewLogin(url)) => {
                    self.move_to(url);
                    return Request::Interrupt(Interruption::NewLogin);
                }
                Err(_) => return Request::Interrupt(Interruption::Closed),
            }
        }
    }

    /// For the time without a connection: commands are dropped, because by the
    /// time they could be sent, nobody expects them any more.
    async fn interruption(&mut self) -> Interruption {
        loop {
            if let Request::Interrupt(interruption) = self.next().await {
                return interruption;
            }
        }
    }
}

/// What a connection depends on. Names and order are for the deck alone, and a
/// new connection would turn it grey.
fn purpose(home: Option<&Home>) -> Option<(Option<&str>, BTreeSet<&str>)> {
    home.map(|home| {
        let entities = home.entities.iter().map(String::as_str).collect();
        (home.url.as_deref(), entities)
    })
}

struct Reporter {
    events: Sender<Event>,
    link: Option<(Link, Option<NoLogin>)>,
    /// As reported since the connection was made.
    entities: HashMap<(Kind, String), EntityState>,
}

impl Reporter {
    fn link(&mut self, link: Link) {
        self.link_and_reason(link, None);
    }

    /// The user has to sign in for this reason.
    fn no_login(&mut self, reason: NoLogin) {
        self.link_and_reason(Link::NeedsLogin, Some(reason));
    }

    fn link_and_reason(&mut self, link: Link, reason: Option<NoLogin>) {
        let now = Some((link, reason));
        if self.link != now {
            self.link = now;
            self.send(Event::HassLink(link));
            if let Some(reason) = reason {
                self.send(Event::HassNoLogin(reason));
            }
        }
        if link != Link::Online {
            self.entities.clear();
        }
    }

    /// The next reports come in any case.
    fn anew(&mut self) {
        self.send(Event::Anew(Integration::Hass));
        self.link = None;
        self.entities.clear();
    }

    /// Reports the entity if it has changed.
    fn entity(&mut self, kind: Kind, id: &str, state: EntityState) {
        let key = (kind, id.to_owned());
        if self.entities.get(&key) != Some(&state) {
            self.entities.insert(key, state.clone());
            self.send(Event::Entity(state));
        }
    }

    fn send(&self, event: Event) {
        // The channel is unbounded; nobody listening means the deck is closing.
        let _ = self.events.try_send(event);
    }
}

enum End {
    Interrupted(Interruption),
    Obstacle(Obstacle),
}

enum Failure {
    /// Trying again would not help or do harm.
    Obstacle(Obstacle),
    Retry(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::TokenRejected => Self::Obstacle(Obstacle::Rejected),
            error => Self::Retry(error.to_string()),
        }
    }
}

async fn stay_connected<S: Store>(
    store: &S,
    target: &Target,
    inputs: &mut Inputs,
    reporter: &mut Reporter,
) -> End {
    let mut backoff = Backoff::new();
    // Home Assistant may be away for hours; every reason is logged only once.
    let mut logged = HashSet::new();
    loop {
        let established = select! {
            biased;
            interruption = inputs.interruption() => return End::Interrupted(interruption),
            established = establish(store, target, reporter) => established,
        };
        let failure = match established {
            Ok(session) => {
                let connected = fl!("hass-log-connected");
                if logged.insert(connected.clone()) {
                    tracing::info!("{connected}");
                }
                let since = Instant::now();
                let error = match session.run(inputs, reporter).await {
                    Ok(interruption) => return End::Interrupted(interruption),
                    Err(error) => error,
                };
                if since.elapsed() >= HEALTHY {
                    backoff.reset();
                    logged.clear();
                }
                error.into()
            }
            Err(failure) => failure,
        };
        let reason = match failure {
            Failure::Obstacle(obstacle) => {
                let reason = match obstacle {
                    Obstacle::Rejected => fl!("hass-log-token-rejected"),
                    Obstacle::Missing => fl!("hass-log-token-missing"),
                    Obstacle::OtherAddress(_) => {
                        fl!("hass-log-other-address", address = &target.address)
                    }
                };
                tracing::warn!("{reason}");
                return End::Obstacle(obstacle);
            }
            Failure::Retry(reason) => reason,
        };
        reporter.link(Link::Offline);
        if !logged.contains(&reason) {
            tracing::warn!("{reason}");
            logged.insert(reason);
        }
        select! {
            biased;
            interruption = inputs.interruption() => return End::Interrupted(interruption),
            () = sleep(backoff.next()) => {}
        }
    }
}

/// A connection that is ready for use, with the state of all entities. Nothing
/// has reported them yet.
async fn establish<'a, S: Store>(
    store: &S,
    target: &'a Target,
    reporter: &mut Reporter,
) -> Result<Session<'a>, Failure> {
    let login = Login::read(store)
        .await
        .map_err(|error| Failure::Retry(format!("{error:#}")))?
        .ok_or(Failure::Obstacle(Obstacle::Missing))?;
    // Before anything is opened.
    let token = login
        .for_address(&target.url)
        .ok_or_else(|| Failure::Obstacle(Obstacle::OtherAddress(target.url.clone())))?;
    let mut connection = Connection::open(&target.url).await?;
    reporter.link(Link::Connecting);
    connection.authenticate(token).await?;

    let ids: Vec<&str> = target
        .entities
        .iter()
        .map(|(_, id)| id.as_str())
        .filter(|id| is_entity_id(id))
        .collect();
    let mut states = States::default();
    // An empty list would mean all entities.
    let subscription = if ids.is_empty() {
        None
    } else {
        let (subscription, first) = connection.subscribe(&ids).await?;
        states.apply(&first);
        Some(subscription)
    };
    Ok(Session {
        connection,
        entities: &target.entities,
        subscription,
        states,
        calls: HashMap::new(),
        dimming: HashMap::new(),
        received: Instant::now(),
        ping: None,
    })
}

/// A working connection. Its states change only with what Home Assistant says.
struct Session<'a> {
    connection: Connection,
    entities: &'a [(Kind, String)],
    subscription: Option<u64>,
    states: States,
    /// Which entity a call that has not been answered yet is for.
    calls: HashMap<u64, (Kind, String)>,
    dimming: HashMap<String, Throttle>,
    /// When the last message arrived.
    received: Instant,
    ping: Option<Ping>,
}

struct Ping {
    id: u64,
    until: Instant,
}

impl Session<'_> {
    async fn run(
        mut self,
        inputs: &mut Inputs,
        reporter: &mut Reporter,
    ) -> Result<Interruption, Error> {
        let end = self.serve(inputs, reporter).await;
        if matches!(end, Err(Error::NoAnswer)) {
            self.connection.abandon();
        }
        end
    }

    async fn serve(
        &mut self,
        inputs: &mut Inputs,
        reporter: &mut Reporter,
    ) -> Result<Interruption, Error> {
        self.report(reporter);
        reporter.link(Link::Online);
        loop {
            let heartbeat = match &self.ping {
                Some(ping) => ping.until,
                None => self.received + QUIET,
            };
            let dimming = self.dimming.values().filter_map(Throttle::due).min();
            let deadline = dimming.map_or(heartbeat, |due| due.min(heartbeat));
            select! {
                // A command has to act on the latest news.
                biased;
                message = self.connection.receive() => {
                    self.received = Instant::now();
                    self.handle(&message?, reporter);
                }
                () = sleep_until(deadline) => self.expire().await?,
                request = inputs.next() => match request {
                    Request::Command(command) => self.command(command).await?,
                    Request::Interrupt(interruption) => return Ok(interruption),
                },
            }
        }
    }

    fn report(&self, reporter: &mut Reporter) {
        for (kind, id) in self.entities {
            reporter.entity(*kind, id, self.states.entity(*kind, id));
        }
    }

    fn handle(&mut self, message: &Value, reporter: &mut Reporter) {
        let id = message["id"].as_u64();
        match message["type"].as_str() {
            Some("event") if id.is_some() && id == self.subscription => {
                self.states.apply(&message["event"]);
                self.report(reporter);
            }
            Some("pong") => {
                self.ping.take_if(|ping| Some(ping.id) == id);
            }
            Some("result") => {
                let Some((kind, entity)) = id.and_then(|id| self.calls.remove(&id)) else {
                    return;
                };
                if let Err(refusal) = refusal(message) {
                    let refusal = refusal.to_string();
                    tracing::warn!(
                        "{}",
                        fl!("hass-not-switched", id = &entity, refusal = refusal)
                    );
                    // Whoever has shown the wish already can take it back.
                    let state = self.states.entity(kind, &entity);
                    reporter.send(Event::Entity(state));
                }
            }
            _ => {}
        }
    }

    async fn command(&mut self, command: HassCmd) -> Result<(), Error> {
        let (kind, id) = command.target();
        let is_target = |(other, configured): &(Kind, String)| *other == kind && configured == id;
        if !self.entities.iter().any(is_target) {
            return Ok(());
        }
        match command {
            HassCmd::Dim(id, percent) => {
                let throttle = self
                    .dimming
                    .entry(id.clone())
                    .or_insert_with(|| Throttle::new(DIM_INTERVAL));
                match throttle.push(percent, Instant::now()) {
                    Some(percent) => self.call(&HassCmd::Dim(id, percent)).await,
                    None => Ok(()),
                }
            }
            HassCmd::ToggleLight { ref id, seen } => {
                let state = self.states.entity(kind, id);
                if !matches!(state, EntityState::Light { on: Some(on), .. } if on == seen) {
                    tracing::info!("{}", fl!("hass-tap-outdated", id = id));
                    return Ok(());
                }
                // Otherwise the end of a swipe would switch the light on again.
                if let Some(throttle) = self.dimming.get_mut(id) {
                    throttle.finish();
                }
                self.call(&command).await
            }
            command => self.call(&command).await,
        }
    }

    async fn call(&mut self, command: &HassCmd) -> Result<(), Error> {
        let (kind, id) = command.target();
        if let Some(call) = Call::new(command, &self.states.entity(kind, id)) {
            let number = self.connection.send(call.request()).await?;
            self.calls.insert(number, (kind, call.entity));
        }
        Ok(())
    }

    /// A deadline has passed.
    async fn expire(&mut self) -> Result<(), Error> {
        let now = Instant::now();
        let mut waiting = Vec::new();
        for (id, throttle) in &mut self.dimming {
            if throttle.due().is_some_and(|due| due <= now) {
                let percent = throttle.finish();
                waiting.extend(percent.map(|percent| HassCmd::Dim(id.clone(), percent)));
            }
        }
        for command in waiting {
            self.call(&command).await?;
        }
        match &self.ping {
            Some(ping) if ping.until <= now => return Err(Error::NoAnswer),
            None if self.received + QUIET <= now => {
                let id = self.connection.send(json!({ "type": "ping" })).await?;
                let until = now + PONG;
                self.ping = Some(Ping { id, until });
            }
            _ => {}
        }
        Ok(())
    }
}
