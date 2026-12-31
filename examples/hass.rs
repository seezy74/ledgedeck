//! Prints what the integration reports about the configured devices of the real
//! Home Assistant, without the deck. Never sends a command. Ctrl+C ends it.
//! Needs a login from `ledgedeck setup home-assistant`.

use std::{env, fs, path::PathBuf};

use anyhow::Context;
use ledgedeck::config;
use ledgedeck::hass::{Input, client};
use ledgedeck::secrets::Keyring;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let var = |name| env::var_os(name).map(PathBuf::from);
    let path = config::default_path(var("XDG_CONFIG_HOME"), var("HOME")).context("no HOME")?;
    let config = config::parse(&fs::read_to_string(path)?)?;

    let (inputs, receiver) = async_channel::unbounded();
    inputs.try_send(Input::Configured(config.home))?;
    let (sender, events) = async_channel::unbounded();
    let print = async {
        while let Ok(event) = events.recv().await {
            println!("{event:?}");
        }
    };
    tokio::join!(client::run(Keyring::unattended(), receiver, sender), print);
    Ok(())
}
