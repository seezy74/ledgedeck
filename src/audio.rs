//! Volume and mute of the default output, over PipeWire's PulseAudio interface.
//! Everything of libpulse stays on the thread this module starts.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Sender;
use libpulse_binding::callbacks::ListResult;
use libpulse_binding::context::subscribe::InterestMaskSet;
use libpulse_binding::context::{Context, FlagSet, State, introspect::SinkInfo};
use libpulse_binding::mainloop::threaded::Mainloop;
use libpulse_binding::volume::{ChannelVolumes, Volume};

use crate::backoff::Backoff;
use crate::fl;
use crate::state::Event;

/// A server that does not answer by then is given up on.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
/// What the server makes the default when it has no output at all.
const NO_DEVICE: &str = "auto_null";

/// Volume on PulseAudio's own scale, the number other mixers show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeState {
    pub percent: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeCmd {
    Set(u8),
    ToggleMute,
}

/// The default output as far as the deck shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Output {
    /// Another number for every other device.
    pub device: u64,
    pub state: VolumeState,
}

/// A command for one particular device. It is dropped if that one is not the
/// default output any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceCmd {
    pub device: u64,
    pub cmd: VolumeCmd,
}

/// Rounded, and never more than 100.
pub fn percent_of(volume: Volume) -> u8 {
    let normal = u64::from(Volume::NORMAL.0);
    let percent = (u64::from(volume.0) * 100 + normal / 2) / normal;
    percent.min(100) as u8
}

/// Never more than the volume of 100 percent.
pub fn volume_of(percent: u8) -> Volume {
    let normal = u64::from(Volume::NORMAL.0);
    Volume(((u64::from(percent.min(100)) * normal + 50) / 100) as u32)
}

/// What [`Control`] asks of the server.
trait Sinks {
    fn set_volume(&mut self, name: &str, volume: &ChannelVolumes);
    fn set_mute(&mut self, name: &str, muted: bool);
}

/// What the server says about an output.
#[derive(Debug, Clone)]
struct Sink {
    name: String,
    index: u32,
    volume: ChannelVolumes,
    muted: bool,
}

fn is_device(name: &str) -> bool {
    // "@DEFAULT_SINK@" is what PipeWire says when it has not chosen one.
    !name.is_empty() && !name.starts_with('@') && name != NO_DEVICE
}

/// Knows the default output and turns commands into requests for it.
#[derive(Default)]
struct Control {
    device: u64,
    sink: Option<Sink>,
    /// The name of the default output; `sink` may still be the former one.
    default: Option<String>,
    /// The channels as last heard above zero, which holds their balance.
    balance: ChannelVolumes,
    /// A mute state that has been asked for and not been reported yet.
    asked_mute: Option<bool>,
}

impl Control {
    /// Returns the name of the output to ask about.
    fn default_named(&mut self, name: Option<&str>) -> Option<&str> {
        self.default = name.filter(|name| is_device(name)).map(str::to_owned);
        self.default.as_deref()
    }

    fn is_default(&self, name: &str) -> bool {
        self.default.as_deref() == Some(name)
    }

    fn sink(&mut self, sink: Option<Sink>) {
        let identity = |sink: &Sink| (sink.name.clone(), sink.index);
        let same = self.sink.as_ref().map(identity) == sink.as_ref().map(identity);
        if !same {
            self.device += 1;
        }
        if let Some(sink) = &sink
            && (!same || sink.volume.max().0 > 0 || sink.volume.len() != self.balance.len())
        {
            self.balance = sink.volume;
        }
        self.sink = sink;
        self.asked_mute = None;
    }

    fn output(&self) -> Option<Output> {
        let sink = self.sink.as_ref()?;
        Some(Output {
            device: self.device,
            state: VolumeState {
                percent: percent_of(sink.volume.max()),
                muted: sink.muted,
            },
        })
    }

    fn command(&mut self, command: DeviceCmd, server: &mut impl Sinks) {
        let Some(sink) = &self.sink else {
            return;
        };
        if command.device != self.device || !self.is_default(&sink.name) {
            return;
        }
        match command.cmd {
            VolumeCmd::Set(percent) => {
                let mut volume = self.balance;
                // Invalid volumes would make libpulse-binding panic.
                if volume.is_valid() && volume.scale(volume_of(percent)).is_some() {
                    server.set_volume(&sink.name, &volume);
                }
            }
            VolumeCmd::ToggleMute => {
                let muted = !self.asked_mute.unwrap_or(sink.muted);
                self.asked_mute = Some(muted);
                server.set_mute(&sink.name, muted);
            }
        }
    }
}

fn publish(output: Option<Output>, events: &Sender<Event>, shown: &mut Option<Output>) {
    if *shown != output {
        *shown = output;
        // Nobody listening means the deck is closing.
        let _ = events.try_send(Event::Volume(output));
    }
}

/// What the thread waits for: commands and what libpulse's callbacks report.
enum Message {
    Command(DeviceCmd),
    /// The connection's state has changed.
    State,
    /// Something about the server or an output has changed.
    Changed,
    Default(Option<String>),
    Sink {
        name: String,
        sink: Option<Sink>,
    },
}

/// Sends commands to the audio thread.
#[derive(Debug, Clone)]
pub struct Audio(mpsc::Sender<Message>);

/// The audio thread's end of [`channel`].
pub struct Inbox {
    sender: mpsc::Sender<Message>,
    messages: mpsc::Receiver<Message>,
}

pub fn channel() -> (Audio, Inbox) {
    let (sender, messages) = mpsc::channel();
    (Audio(sender.clone()), Inbox { sender, messages })
}

impl Audio {
    /// `false` if the audio thread is gone.
    pub fn send(&self, command: DeviceCmd) -> bool {
        self.0.send(Message::Command(command)).is_ok()
    }
}

#[cfg(test)]
impl Inbox {
    pub(crate) fn command(&self) -> Option<DeviceCmd> {
        match self.messages.try_recv() {
            Ok(Message::Command(command)) => Some(command),
            _ => None,
        }
    }
}

/// Follows the default output on a thread of its own. `server` is the address
/// of a PulseAudio server, the user's one if there is none.
pub fn start(inbox: Inbox, server: Option<String>, events: Sender<Event>) -> io::Result<()> {
    thread::Builder::new()
        .name("audio".into())
        .spawn(move || run(&inbox, server.as_deref(), &events))?;
    Ok(())
}

fn run(inbox: &Inbox, server: Option<&str>, events: &Sender<Event>) {
    let mut backoff = Backoff::new();
    let mut control = Control::default();
    let mut shown = None;
    let mut logged = false;
    loop {
        match Connection::open(inbox, server) {
            Ok(mut connection) => {
                backoff.reset();
                logged = false;
                connection.follow(inbox, &mut control, events, &mut shown);
                tracing::warn!("{}", fl!("audio-lost"));
            }
            Err(error) if !logged => {
                tracing::warn!("{}", fl!("audio-no-volume", error = error));
                logged = true;
            }
            Err(_) => {}
        }
        control.sink(None);
        publish(None, events, &mut shown);

        // Commands without a connection are dropped, and so is what the old
        // one still had to say.
        let until = Instant::now() + backoff.next();
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match inbox.messages.recv_timeout(left) {
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// A connection with its own main loop thread. libpulse's objects may only be
/// touched while that loop is locked.
struct Connection {
    // Dropped before the main loop it lives on.
    context: Context,
    mainloop: Mainloop,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.mainloop.lock();
        self.context.set_state_callback(None);
        self.context.set_subscribe_callback(None);
        self.context.disconnect();
        self.mainloop.unlock();
        self.mainloop.stop();
    }
}

impl Connection {
    /// Returns once the server has accepted the connection.
    fn open(inbox: &Inbox, server: Option<&str>) -> Result<Self, String> {
        let mainloop = Mainloop::new().ok_or_else(|| fl!("audio-no-mainloop"))?;
        let context = Context::new(&mainloop, "LedgeDeck");
        let context = context.ok_or_else(|| fl!("audio-no-context"))?;
        let mut connection = Self { context, mainloop };
        let sender = inbox.sender.clone();
        connection
            .context
            .set_state_callback(Some(Box::new(move || {
                let _ = sender.send(Message::State);
            })));
        connection
            .context
            .connect(server, FlagSet::NOAUTOSPAWN, None)
            .map_err(|error| error.to_string().unwrap_or_default())?;
        connection
            .mainloop
            .start()
            .map_err(|error| error.to_string().unwrap_or_default())?;

        let until = Instant::now() + CONNECT_LIMIT;
        loop {
            match connection.state() {
                State::Ready => return Ok(connection),
                State::Failed | State::Terminated => {
                    return Err(fl!("audio-unavailable"));
                }
                _ => {}
            }
            let left = until.saturating_duration_since(Instant::now());
            // Commands that arrive now are dropped.
            if inbox.messages.recv_timeout(left).is_err() {
                return Err(fl!("timed-out"));
            }
        }
    }

    fn state(&mut self) -> State {
        self.mainloop.lock();
        let state = self.context.get_state();
        self.mainloop.unlock();
        state
    }

    /// Calls into libpulse, but only while the connection stands: without one
    /// libpulse-binding would panic.
    fn with(&mut self, call: impl FnOnce(&mut Context)) {
        self.mainloop.lock();
        if self.context.get_state() == State::Ready {
            call(&mut self.context);
        }
        self.mainloop.unlock();
    }

    /// Serves the connection until it is lost.
    fn follow(
        &mut self,
        inbox: &Inbox,
        control: &mut Control,
        events: &Sender<Event>,
        shown: &mut Option<Output>,
    ) {
        let sender = inbox.sender.clone();
        self.with(|context| {
            context.set_subscribe_callback(Some(Box::new(move |_, _, _| {
                let _ = sender.send(Message::Changed);
            })));
            let mask = InterestMaskSet::SINK | InterestMaskSet::SERVER;
            context.subscribe(mask, |_| {});
        });
        self.ask_default(inbox);

        while let Ok(message) = inbox.messages.recv() {
            match message {
                Message::State => {
                    if self.state() != State::Ready {
                        return;
                    }
                }
                Message::Changed => self.ask_default(inbox),
                Message::Default(name) => match control.default_named(name.as_deref()) {
                    Some(name) => self.ask_sink(inbox, name),
                    None => control.sink(None),
                },
                // An answer about a former default is of no interest.
                Message::Sink { name, sink } => {
                    if control.is_default(&name) {
                        control.sink(sink);
                    }
                }
                Message::Command(command) => control.command(command, self),
            }
            publish(control.output(), events, shown);
        }
    }

    fn ask_default(&mut self, inbox: &Inbox) {
        let sender = inbox.sender.clone();
        self.with(|context| {
            context.introspect().get_server_info(move |info| {
                let name = info.default_sink_name.as_deref().map(str::to_owned);
                let _ = sender.send(Message::Default(name));
            });
        });
    }

    fn ask_sink(&mut self, inbox: &Inbox, name: &str) {
        let sender = inbox.sender.clone();
        let wanted = name.to_owned();
        self.with(|context| {
            let found = Rc::new(RefCell::new(None));
            context
                .introspect()
                .get_sink_info_by_name(name, move |result| match result {
                    ListResult::Item(info) => *found.borrow_mut() = Some(Sink::from(info)),
                    ListResult::End | ListResult::Error => {
                        let _ = sender.send(Message::Sink {
                            name: wanted.clone(),
                            sink: found.borrow_mut().take(),
                        });
                    }
                });
        });
    }
}

impl From<&SinkInfo<'_>> for Sink {
    fn from(info: &SinkInfo<'_>) -> Self {
        Self {
            name: info.name.as_deref().unwrap_or_default().to_owned(),
            index: info.index,
            volume: info.volume,
            muted: info.mute,
        }
    }
}

impl Sinks for Connection {
    fn set_volume(&mut self, name: &str, volume: &ChannelVolumes) {
        self.with(|context| {
            context
                .introspect()
                .set_sink_volume_by_name(name, volume, None);
        });
    }

    fn set_mute(&mut self, name: &str, muted: bool) {
        self.with(|context| {
            context
                .introspect()
                .set_sink_mute_by_name(name, muted, None);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Vec<String>);

    impl Sinks for Fake {
        fn set_volume(&mut self, name: &str, volume: &ChannelVolumes) {
            let channels = volume.get()[..usize::from(volume.len())].iter();
            let values: Vec<u32> = channels.map(|v| v.0).collect();
            self.0.push(format!("{name} {values:?}"));
        }

        fn set_mute(&mut self, name: &str, muted: bool) {
            self.0.push(format!("{name} muted={muted}"));
        }
    }

    fn channels(values: &[u32]) -> ChannelVolumes {
        let mut volume = ChannelVolumes::default();
        volume.set_len(values.len() as u8);
        for (channel, value) in volume.get_mut().iter_mut().zip(values) {
            *channel = Volume(*value);
        }
        volume
    }

    fn sink(name: &str, index: u32, values: &[u32]) -> Sink {
        Sink {
            name: name.to_owned(),
            index,
            volume: channels(values),
            muted: false,
        }
    }

    fn with(sink: Sink) -> Control {
        let mut control = Control::default();
        control.default_named(Some(&sink.name));
        control.sink(Some(sink));
        control
    }

    fn set(control: &mut Control, device: u64, percent: u8) -> Vec<String> {
        let mut fake = Fake::default();
        let cmd = VolumeCmd::Set(percent);
        control.command(DeviceCmd { device, cmd }, &mut fake);
        fake.0
    }

    #[test]
    fn percent_is_pulseaudios_own_scale() {
        for (percent, raw) in [(0, 0), (50, 32768), (100, 65536)] {
            assert_eq!(volume_of(percent), Volume(raw));
            assert_eq!(percent_of(Volume(raw)), percent);
        }
        for percent in 0..=100 {
            assert_eq!(percent_of(volume_of(percent)), percent);
        }
    }

    #[test]
    fn more_than_100_percent_is_shown_as_100_and_never_set() {
        assert_eq!(percent_of(Volume(98304)), 100);
        assert_eq!(volume_of(150), Volume::NORMAL);
        let mut control = with(sink("a", 1, &[98304, 98304]));
        let output = control.output().unwrap();
        assert_eq!(output.state.percent, 100);
        assert_eq!(set(&mut control, output.device, 200), ["a [65536, 65536]"]);
    }

    #[test]
    fn all_channels_are_set_and_keep_their_balance() {
        let mut control = with(sink("a", 1, &[65536, 32768]));
        let device = control.output().unwrap().device;
        assert_eq!(control.output().unwrap().state.percent, 100);
        assert_eq!(set(&mut control, device, 50), ["a [32768, 16384]"]);
        // Also after a way through zero.
        control.sink(Some(sink("a", 1, &[0, 0])));
        assert_eq!(set(&mut control, device, 100), ["a [65536, 32768]"]);
    }

    #[test]
    fn toggling_mute_leaves_the_volume_alone() {
        let mut control = with(sink("a", 1, &[100, 100]));
        let device = control.output().unwrap().device;
        let mut fake = Fake::default();
        let toggle = DeviceCmd {
            device,
            cmd: VolumeCmd::ToggleMute,
        };
        control.command(toggle, &mut fake);
        // A second tap before the server has answered.
        control.command(toggle, &mut fake);
        assert_eq!(fake.0, ["a muted=true", "a muted=false"]);
        control.sink(Some(Sink {
            muted: true,
            ..sink("a", 1, &[100, 100])
        }));
        assert!(control.output().unwrap().state.muted);
        // Changing the volume sends nothing about mute.
        assert_eq!(set(&mut control, device, 50), ["a [32768, 32768]"]);
    }

    #[test]
    fn a_command_for_a_former_default_device_is_dropped() {
        let mut control = with(sink("a", 1, &[100]));
        let old = control.output().unwrap().device;
        // The new default is known before its volume is.
        control.default_named(Some("b"));
        assert_eq!(set(&mut control, old, 80), [""; 0]);
        control.sink(Some(sink("b", 2, &[100])));
        let new = control.output().unwrap().device;
        assert_ne!(new, old);
        assert_eq!(set(&mut control, old, 80), [""; 0]);
        assert_eq!(set(&mut control, new, 100), ["b [65536]"]);
        // Plugged in again under the same name.
        control.sink(Some(sink("b", 3, &[100])));
        assert_ne!(control.output().unwrap().device, new);
    }

    #[test]
    fn without_a_device_there_is_nothing_to_show_or_to_set() {
        let mut control = with(sink("a", 1, &[100]));
        let device = control.output().unwrap().device;
        control.sink(None);
        assert_eq!(control.output(), None);
        assert_eq!(set(&mut control, device, 50), [""; 0]);
        control.sink(Some(sink("a", 1, &[100])));
        assert_ne!(control.output().unwrap().device, device);
    }

    #[test]
    fn the_placeholder_of_an_empty_server_is_no_device() {
        assert!(!is_device("auto_null"));
        assert!(!is_device(""));
        assert!(!is_device("@DEFAULT_SINK@"));
        assert!(is_device("alsa_output.pci"));
    }

    #[test]
    fn only_changes_are_published() {
        let (events, seen) = async_channel::unbounded();
        let mut shown = None;
        let mut control = with(sink("a", 1, &[32768]));
        publish(control.output(), &events, &mut shown);
        publish(control.output(), &events, &mut shown);
        control.sink(None);
        publish(control.output(), &events, &mut shown);
        assert!(matches!(seen.try_recv(), Ok(Event::Volume(Some(_)))));
        assert_eq!(seen.try_recv(), Ok(Event::Volume(None)));
        assert!(seen.is_empty());
    }
}
