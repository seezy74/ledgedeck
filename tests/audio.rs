//! Against a PipeWire of its own in a temporary directory, without any hardware
//! module. It never talks to the user's server. Ignored by default, because it
//! needs PipeWire and its tools: `cargo test --test audio -- --ignored`.

use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use ledgedeck::audio::{self, Audio, DeviceCmd, Output, VolumeCmd};
use ledgedeck::state::Event;

const LIMIT: Duration = Duration::from_secs(15);

fn config(dir: &Path) -> String {
    let sink = |name| {
        format!(
            "{{ factory = adapter args = {{ factory.name = support.null-audio-sink \
             node.name = {name} media.class = Audio/Sink audio.position = [ FL FR ] \
             object.linger = true }} }}"
        )
    };
    format!(
        r#"context.properties = {{ core.daemon = true core.name = pipewire-0 support.dbus = false }}
context.spa-libs = {{
    audio.convert.* = audioconvert/libspa-audioconvert
    support.*       = support/libspa-support
}}
context.modules = [
    {{ name = libpipewire-module-protocol-native }}
    {{ name = libpipewire-module-metadata }}
    {{ name = libpipewire-module-spa-node-factory }}
    {{ name = libpipewire-module-client-node }}
    {{ name = libpipewire-module-access args = {{ }} }}
    {{ name = libpipewire-module-adapter }}
    {{ name = libpipewire-module-protocol-pulse }}
]
context.objects = [
    {{ factory = metadata args = {{ metadata.name = default }} }}
    {}
    {}
]
pulse.properties = {{ server.address = [ "unix:{}/native" ] }}
"#,
        sink("first"),
        sink("second"),
        dir.display()
    )
}

/// A program that sees nothing but the temporary directory.
fn private(dir: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("PIPEWIRE_RUNTIME_DIR", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state"));
    command
}

struct Server<'a> {
    dir: &'a Path,
    process: Child,
}

impl<'a> Server<'a> {
    fn start(dir: &'a Path) -> Self {
        fs::write(dir.join("pipewire.conf"), config(dir)).unwrap();
        let process = private(dir, "pipewire")
            .arg("-c")
            .arg(dir.join("pipewire.conf"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let server = Self { dir, process };
        let until = Instant::now() + LIMIT;
        while !server.pactl(&["list", "short", "sinks"]).contains("second") {
            assert!(
                Instant::now() < until,
                "the private server does not come up"
            );
            thread::sleep(Duration::from_millis(20));
        }
        server
    }

    fn pactl(&self, args: &[&str]) -> String {
        let address = format!("unix:{}/native", self.dir.display());
        let output = private(self.dir, "pactl")
            .args(["--server", &address])
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// The session manager's part, which the private server does not have.
    fn make_default(&self, name: &str) {
        let value = format!("{{\"name\":\"{name}\"}}");
        let status = private(self.dir, "pw-metadata")
            .args(["0", "default.audio.sink", &value, "Spa:String:JSON"])
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

impl Drop for Server<'_> {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Deck {
    audio: Audio,
    events: Receiver<Event>,
}

impl Deck {
    /// The next output that fits.
    fn until(&self, wanted: impl Fn(Option<Output>) -> bool) -> Option<Output> {
        let until = Instant::now() + LIMIT;
        let mut last = None;
        while Instant::now() < until {
            match self.events.try_recv() {
                Ok(Event::Volume(output)) if wanted(output) => return output,
                Ok(event) => last = Some(event),
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        }
        panic!("nothing fitting, last: {last:?}");
    }

    fn until_percent(&self, percent: u8) -> Output {
        self.until(|o| o.is_some_and(|o| o.state.percent == percent))
            .unwrap()
    }

    fn send(&self, device: u64, cmd: VolumeCmd) {
        assert!(self.audio.send(DeviceCmd { device, cmd }));
    }
}

#[test]
#[ignore = "needs pipewire, pactl and pw-metadata in /usr/bin"]
fn volume_mute_and_default_device_against_a_private_server() {
    for program in ["pipewire", "pactl", "pw-metadata"] {
        let path = Path::new("/usr/bin").join(program);
        assert!(path.exists(), "{program} is not installed");
    }
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let server = Server::start(dir);
    server.make_default("first");

    let (audio, inbox) = audio::channel();
    let (sender, events) = async_channel::unbounded();
    let address = format!("unix:{}/native", dir.display());
    audio::start(inbox, Some(address), sender).unwrap();
    let deck = Deck { audio, events };

    let first = deck.until(|o| o.is_some()).unwrap();
    assert!(!first.state.muted);
    // Every number is read back as it was set.
    for percent in (0..100).chain([37]) {
        deck.send(first.device, VolumeCmd::Set(percent));
        deck.until_percent(percent);
    }
    assert!(server.pactl(&["get-sink-volume", "first"]).contains("37%"));

    server.pactl(&["set-sink-volume", "first", "65536", "32768"]);
    deck.until_percent(100);
    deck.send(first.device, VolumeCmd::Set(50));
    deck.until_percent(50);
    let volume = server.pactl(&["get-sink-volume", "first"]);
    assert!(
        volume.contains("32768") && volume.contains("16384"),
        "{volume}"
    );

    // Louder than the deck goes: shown as 100 and left alone.
    server.pactl(&["set-sink-volume", "first", "130%"]);
    deck.until_percent(100);
    assert!(server.pactl(&["get-sink-volume", "first"]).contains("130%"));

    deck.send(first.device, VolumeCmd::ToggleMute);
    deck.until(|o| o.is_some_and(|o| o.state.muted));
    deck.send(first.device, VolumeCmd::Set(20));
    let quiet = deck.until_percent(20);
    assert!(quiet.state.muted, "changing the volume does not unmute");

    server.make_default("second");
    let second = deck
        .until(|o| o.is_some_and(|o| o.device != first.device))
        .unwrap();
    deck.send(first.device, VolumeCmd::Set(5));
    deck.send(second.device, VolumeCmd::Set(60));
    deck.until_percent(60);
    assert!(server.pactl(&["get-sink-volume", "first"]).contains("20%"));
    assert!(server.pactl(&["get-sink-volume", "second"]).contains("60%"));

    drop(server);
    deck.until(|o| o.is_none());
    deck.send(second.device, VolumeCmd::Set(80));

    let server = Server::start(dir);
    server.make_default("second");
    let again = deck.until(|o| o.is_some()).unwrap();
    assert_ne!(again.device, second.device);
    assert_eq!(
        again.state.percent, 100,
        "a command without a server is lost"
    );
}
