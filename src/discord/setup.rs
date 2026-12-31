//! The guided login: `ledgedeck setup discord`, or in the settings window.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, anyhow};
use serde_json::json;

use super::auth::{KIND, Pkce, REDIRECT, SCOPES, Stored, TokenError};
use super::client::Services;
use super::rpc::{Connection, Error};
use crate::config;
use crate::dialogue::{Dialogue, Guide, Question, store_login};
use crate::fl;
use crate::secrets::{Secret, Store};

/// Somebody has to read and click a window in Discord.
const CONSENT_LIMIT: Duration = Duration::from_secs(120);

const PORTAL: &str = "https://discord.com/developers/applications";

/// Leads through the login and returns the application ID. Reads the voice
/// settings to check the result, but never changes them.
pub async fn run<S: Store>(
    services: &Services<S>,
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
    services.store.get(KIND).await?;

    let guide = Guide {
        text: fl!("discord-guide") + "\n",
        page: Some(PORTAL.into()),
        copy: Some(REDIRECT),
    };
    dialogue.explain(&guide).await?;
    let client_id = ask_for_id(dialogue, current.discord_client_id).await?;

    dialogue.wait(&format!("\n{}", fl!("discord-wait-connection")))?;
    let mut connection = Connection::open(&services.runtime_dir)
        .await
        .map_err(|error| explain(error, dialogue))?;
    connection
        .handshake(&client_id)
        .await
        .map_err(|error| explain(error, dialogue))?;
    dialogue.wait(&format!("\n{}", fl!("discord-wait-consent")))?;
    let pkce = Pkce::new().with_context(|| fl!("discord-no-random"))?;
    let code = authorize(&mut connection, &client_id, &pkce)
        .await
        .map_err(|error| match error {
            Error::Refused {
                redirect_missing: false,
                ..
            } => {
                let error = error.to_string();
                anyhow!(dialogue.wording(
                    fl!("discord-refused-terminal", error = &error),
                    fl!("discord-refused-window", error = &error),
                ))
            }
            error => explain(error, dialogue),
        })?;

    dialogue.wait(&fl!("discord-wait-login"))?;
    let tokens = services
        .endpoint
        .exchange(&client_id, &code, &pkce.verifier)
        .await
        .map_err(|error| match error {
            TokenError::Rejected => anyhow!(fl!("discord-rejected")),
            TokenError::Unavailable { reason, .. } => {
                anyhow!(fl!("discord-try-later", reason = reason))
            }
        })?;
    connection
        .authenticate(&tokens.access)
        .await
        .map_err(|error| explain(error, dialogue))?;
    let voice = connection
        .voice()
        .await
        .map_err(|error| explain(error, dialogue))?;
    // Only now, so that an attempt that fails leaves the previous login alone.
    let login = Stored {
        client_id: Some(client_id.clone()),
        tokens,
    };
    let backup = dialogue.session_backup();
    let enter = |path: &Path| config::set_discord_client_id(path, &client_id, backup.as_ref());
    let secret = login.to_secret();
    store_login(dialogue, &services.store, KIND, secret, config, enter).await?;

    let mic = if voice.mic_silent() { "muted" } else { "on" };
    let sound = if voice.deaf { "deafened" } else { "on" };
    let done = fl!("discord-done", mic = mic, sound = sound);
    dialogue.finish(&format!("\n{done}"))?;
    Ok(client_id)
}

async fn ask_for_id(
    dialogue: &mut impl Dialogue,
    configured: Option<String>,
) -> anyhow::Result<String> {
    let question = Question {
        name: fl!("discord-id-name"),
        hint: None,
        default: configured.filter(|id| is_id(id)),
    };
    loop {
        let line = dialogue.ask(&question).await?;
        match (line.trim(), &question.default) {
            ("", Some(id)) => return Ok(id.clone()),
            (id, _) if is_id(id) => return Ok(id.to_owned()),
            _ => dialogue.refuse(&fl!("discord-id-digits"))?,
        }
    }
}

fn is_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

async fn authorize(
    connection: &mut Connection,
    client_id: &str,
    pkce: &Pkce,
) -> Result<Secret, Error> {
    // Discord refuses a `redirect_uri` here, although it requires one to be
    // registered for the application.
    let request = json!({
        "cmd": "AUTHORIZE",
        "args": {
            "client_id": client_id,
            "scopes": SCOPES,
            "code_challenge": pkce.challenge,
            "code_challenge_method": "S256",
        },
    });
    let answer = connection.call(request, CONSENT_LIMIT).await?;
    let code = answer["code"].as_str().ok_or(Error::Unreadable)?;
    Ok(Secret::new(code))
}

fn explain(error: Error, dialogue: &impl Dialogue) -> anyhow::Error {
    match error {
        Error::NotRunning => anyhow!(fl!("discord-start-first")),
        Error::Blocked | Error::NoAnswer => anyhow!(fl!("discord-blocked")),
        Error::Refused {
            redirect_missing: true,
            ..
        } => {
            let again = dialogue.wording(
                fl!("discord-redirect-again-terminal"),
                fl!("discord-redirect-again-window"),
            );
            anyhow!("{}\n{again}", fl!("discord-redirect-missing"))
        }
        error if error.is_unknown_application() => anyhow!(fl!("discord-unknown-id")),
        error => anyhow!(fl!("discord-try-again", error = error.to_string())),
    }
}
