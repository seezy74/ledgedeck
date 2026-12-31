//! The guided login: `ledgedeck setup home-assistant`, or in the settings window.

use std::path::Path;

use anyhow::anyhow;
use reqwest::Url;

use super::KIND;
use super::connection::{Connection, Error};
use super::login::Login;
use super::protocol::{AddressError, brief_address, plain_address, websocket_url};
use crate::config;
use crate::dialogue::{Dialogue, Guide, Question, store_login};
use crate::fl;
use crate::secrets::{Secret, Store};

/// Leads through the login and returns the address. Only signs in to check the
/// answers; it reads no devices and switches nothing.
pub async fn run<S: Store>(
    store: &S,
    config: &Path,
    dialogue: &mut impl Dialogue,
) -> anyhow::Result<String> {
    // Whatever would fail at the end should fail before the work begins.
    let current = config::load_or_create(config)?.map_err(|error| {
        let path = config.display().to_string();
        anyhow!(fl!(
            "login-config-invalid",
            path = path,
            error = error.to_string()
        ))
    })?;
    Login::read(store).await?;

    // It is offered to the user, who has to see what it is.
    let configured = current.home.and_then(|home| home.url);
    let configured = configured.and_then(|url| plain_address(&url).ok());
    let guide = Guide {
        text: fl!("hass-guide") + "\n",
        // Where the user's own tokens are.
        page: configured
            .as_ref()
            .map(|address| format!("{address}/profile")),
        copy: None,
    };
    dialogue.explain(&guide).await?;
    let (address, url, token) = loop {
        let (address, url) = ask_for_address(dialogue, configured.clone()).await?;
        if let Some(token) = ask_for_token(dialogue, &address).await? {
            break (address, url, token);
        }
    };

    dialogue.wait(&fl!("hass-wait-login"))?;
    let rejected = dialogue.wording(
        fl!("hass-token-rejected-terminal"),
        fl!("hass-token-rejected-window"),
    );
    let mut connection = Connection::open(&url)
        .await
        .map_err(|error| explain(error, &rejected))?;
    if let Err(error) = connection.authenticate(&token).await {
        if matches!(error, Error::TokenRejected) {
            dialogue.reject_secret();
        }
        return Err(explain(error, &rejected));
    }

    let backup = dialogue.session_backup();
    let enter = |path: &Path| config::set_home_url(path, &address, backup.as_ref());
    let secret = Login::new(url, token).to_secret();
    store_login(dialogue, store, KIND, secret, config, enter).await?;
    let done = fl!("hass-done", version = connection.version());
    let next = dialogue.wording(fl!("hass-next-terminal"), fl!("hass-next-window"));
    dialogue.finish(&format!("\n{done}\n{next}"))?;
    Ok(address)
}

/// What the token is called in the question for it: that of this address, as this is
/// the last moment to notice a wrong one.
pub(crate) fn token_name(address: &str) -> String {
    match brief_address(address) {
        Ok(address) => fl!("hass-token-name-for", address = address),
        Err(_) => fl!("hass-token-name"),
    }
}

/// Returns the plain address and that of the WebSocket.
async fn ask_for_address(
    dialogue: &mut impl Dialogue,
    configured: Option<String>,
) -> anyhow::Result<(String, Url)> {
    let question = Question {
        name: fl!("hass-address-name"),
        hint: Some(dialogue.wording(fl!("hass-address-question"), fl!("hass-address-hint"))),
        default: configured,
    };
    loop {
        let line = dialogue.ask(&question).await?;
        let address = match (line.trim(), &question.default) {
            ("", Some(configured)) => configured,
            (typed, _) => typed,
        };
        match plain_address(address).and_then(|plain| Ok((websocket_url(&plain)?, plain))) {
            Ok((url, plain)) => return Ok((plain, url)),
            Err(error @ AddressError::Form) => {
                // The window has its example right above.
                let brief = fl!("hass-address-form-brief");
                let reason = dialogue.wording(error.to_string(), brief);
                dialogue.refuse(&reason)?;
            }
            Err(error) => dialogue.refuse(&error.to_string())?,
        }
    }
}

/// `None` if the user would like to change the address.
async fn ask_for_token(
    dialogue: &mut impl Dialogue,
    address: &str,
) -> anyhow::Result<Option<Secret>> {
    let name = token_name(address);
    loop {
        let Some(line) = dialogue.ask_secret(&name).await? else {
            return Ok(None);
        };
        let token = line.expose().trim();
        // Every wrong attempt counts towards a ban by Home Assistant.
        if !token.is_empty() && token.chars().all(|char| char.is_ascii_graphic()) {
            return Ok(Some(Secret::new(token)));
        }
        dialogue.refuse(&fl!("hass-token-incomplete"))?;
    }
}

/// What to do about an error. `rejected` is what to do about a wrong token, as
/// that depends on where the user is.
pub(super) fn explain(error: Error, rejected: &str) -> anyhow::Error {
    let said = error.to_string();
    anyhow!(match error {
        Error::Unreachable(_) => fl!("hass-check-connection"),
        Error::NotHomeAssistant { .. } => fl!("hass-check-address", error = said),
        Error::TokenRejected => rejected.to_owned(),
        Error::Tls => fl!("hass-check-encryption", error = said),
        _ => fl!("hass-try-again", error = said),
    })
}
