//! Tries the integration against the real Discord, without the deck:
//! `m` toggles the microphone, `t` the sound, `q` quits. Needs a login from
//! `ledgedeck setup discord`.

use std::sync::{Arc, Mutex};
use std::{env, io, path::PathBuf, thread};

use anyhow::Context;
use ledgedeck::config;
use ledgedeck::discord::auth::TokenEndpoint;
use ledgedeck::discord::client::{self, Services};
use ledgedeck::discord::{DiscordCmd, Input, guard};
use ledgedeck::secrets::Keyring;
use ledgedeck::state::Event;
use tokio::time::Instant;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let var = |name| env::var_os(name).map(PathBuf::from);
    let path = config::default_path(var("XDG_CONFIG_HOME"), var("HOME")).context("no HOME")?;
    let config = config::parse(&std::fs::read_to_string(path)?)?;
    let services = Services {
        runtime_dir: var("XDG_RUNTIME_DIR").context("no XDG_RUNTIME_DIR")?,
        store: Keyring::unattended(),
        endpoint: TokenEndpoint::discord(),
    };

    let voice_file = guard::default_path(var("XDG_STATE_HOME"), var("HOME")).context("no HOME")?;

    // The state on the screen, which a command refers to.
    let shown = Arc::new(Mutex::new(None));
    let seen = shown.clone();
    let (inputs, receiver) = async_channel::unbounded();
    inputs.try_send(Input::Configured(config.discord_client_id))?;
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            let line = line.trim();
            if line == "q" {
                break;
            }
            let Some(seen) = *seen.lock().unwrap() else {
                continue;
            };
            let command = match line {
                "m" => DiscordCmd::ToggleMic { seen },
                "t" => DiscordCmd::ToggleDeaf { seen },
                _ => continue,
            };
            if inputs
                .try_send(Input::Command(command, Instant::now()))
                .is_err()
            {
                break;
            }
        }
    });
    let (sender, events) = async_channel::unbounded();
    let print = async {
        while let Ok(event) = events.recv().await {
            println!("{event:?}");
            if let Event::Discord(state) = event {
                *shown.lock().unwrap() = state.voice;
            }
        }
    };
    tokio::join!(client::run(services, voice_file, receiver, sender), print);
    Ok(())
}
