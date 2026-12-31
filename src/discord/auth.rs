//! Signing in to Discord: proof key, tokens and their renewal.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{StatusCode, redirect};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::time::Instant;

use super::rpc;
use crate::fl;
use crate::secrets::{Secret, Store};

/// What the tokens are filed under in the keyring.
pub const KIND: &str = "discord";
pub const SCOPES: [&str; 3] = ["rpc", "rpc.voice.read", "rpc.voice.write"];
/// Has to be entered in the developer portal exactly like this.
pub const REDIRECT: &str = "http://127.0.0.1";

const ENDPOINT: &str = "https://discord.com/api/oauth2/token";
const USER_AGENT: &str = concat!("ledgedeck/", env!("CARGO_PKG_VERSION"));
const LIMIT: Duration = Duration::from_secs(15);
const RENEW_BEFORE: Duration = Duration::from_secs(24 * 60 * 60);
/// Until a renewal that was not possible is tried again, if it can wait.
const RENEW_AGAIN: Duration = Duration::from_secs(15 * 60);
/// Between renewals while Discord refuses the login without blaming the token.
const RENEW_IN_DOUBT: Duration = Duration::from_secs(60 * 60);

/// Proves that whoever redeems the code is the one who asked for it.
#[derive(Debug)]
pub struct Pkce {
    pub verifier: Secret,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> Result<Self, getrandom::Error> {
        let mut random = [0; 48];
        getrandom::fill(&mut random)?;
        Ok(Self::from_verifier(URL_SAFE_NO_PAD.encode(random)))
    }

    fn from_verifier(verifier: String) -> Self {
        Self {
            challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)),
            verifier: Secret::new(verifier),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: Secret,
    pub refresh: Secret,
    pub expires: SystemTime,
}

/// A login as the keyring has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// The application the tokens belong to. `None` in a login that does not say.
    pub client_id: Option<String>,
    pub tokens: Tokens,
}

impl Stored {
    pub fn to_secret(&self) -> Secret {
        let Tokens {
            access,
            refresh,
            expires,
        } = &self.tokens;
        let expires = expires.duration_since(UNIX_EPOCH).unwrap_or_default();
        let mut stored = json!({
            "access_token": access.expose(),
            "refresh_token": refresh.expose(),
            "expires_at": expires.as_secs(),
        });
        if let Some(client_id) = &self.client_id {
            stored["client_id"] = client_id.as_str().into();
        }
        Secret::new(stored.to_string())
    }

    pub fn from_secret(secret: &Secret) -> Option<Self> {
        let stored: Value = serde_json::from_str(secret.expose()).ok()?;
        let expires = Duration::from_secs(stored["expires_at"].as_u64()?);
        Some(Self {
            client_id: stored["client_id"].as_str().map(str::to_owned),
            tokens: Tokens {
                access: Secret::new(stored["access_token"].as_str()?),
                refresh: Secret::new(stored["refresh_token"].as_str()?),
                expires: UNIX_EPOCH.checked_add(expires)?,
            },
        })
    }
}

impl Tokens {
    /// `previous` stays in use if Discord does not send a new refresh token.
    fn from_answer(answer: &Value, previous: Option<&Secret>) -> Option<Self> {
        let lifetime = Duration::from_secs(answer["expires_in"].as_u64()?);
        // Whole seconds, as in the keyring: what the deck has stored must not
        // look like a new login when it is read again.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        let refresh = match answer["refresh_token"].as_str() {
            Some(token) => Secret::new(token),
            None => previous?.clone(),
        };
        Some(Self {
            access: Secret::new(answer["access_token"].as_str()?),
            refresh,
            expires: UNIX_EPOCH.checked_add(Duration::from_secs(now).checked_add(lifetime)?)?,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum TokenError {
    /// Asking again will not help.
    Rejected,
    Unavailable {
        reason: String,
        retry_after: Option<Duration>,
    },
}

/// Where codes and refresh tokens are exchanged.
#[derive(Debug)]
pub struct TokenEndpoint {
    url: String,
}

impl TokenEndpoint {
    pub fn discord() -> Self {
        Self::at(ENDPOINT)
    }

    pub fn at(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }

    pub async fn exchange(
        &self,
        client_id: &str,
        code: &Secret,
        verifier: &Secret,
    ) -> Result<Tokens, TokenError> {
        let form = [
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", code.expose()),
            ("redirect_uri", REDIRECT),
            ("code_verifier", verifier.expose()),
        ];
        self.post(&form, None).await
    }

    pub async fn refresh(&self, client_id: &str, token: &Secret) -> Result<Tokens, TokenError> {
        let form = [
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", token.expose()),
        ];
        self.post(&form, Some(token)).await
    }

    async fn post(
        &self,
        form: &[(&str, &str)],
        previous: Option<&Secret>,
    ) -> Result<Tokens, TokenError> {
        // Needed once a week, so nothing is kept between requests.
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(LIMIT)
            // The form must not travel anywhere else.
            .redirect(redirect::Policy::none())
            .build()
            .map_err(unreachable)?;
        let response = client
            .post(&self.url)
            .form(form)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        if matches!(status, StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED) {
            return Err(TokenError::Rejected);
        }
        if !status.is_success() {
            return Err(TokenError::Unavailable {
                reason: fl!("discord-service-status", status = status.to_string()),
                retry_after: retry_after(response.headers()),
            });
        }
        let body = response.bytes().await.map_err(unreachable)?;
        serde_json::from_slice(&body)
            .ok()
            .and_then(|answer| Tokens::from_answer(&answer, previous))
            .ok_or_else(|| TokenError::Unavailable {
                reason: fl!("discord-service-unclear"),
                retry_after: None,
            })
    }
}

fn unreachable(error: reqwest::Error) -> TokenError {
    let error = format!("{:#}", anyhow::Error::from(error));
    TokenError::Unavailable {
        reason: fl!("discord-service-unavailable", error = error),
        retry_after: None,
    }
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers.get(RETRY_AFTER)?.to_str().ok()?.parse().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}

/// Why there is no connection.
#[derive(Debug)]
pub enum Failure {
    /// Pointless until the user has signed in again.
    NeedsLogin(String),
    Retry {
        reason: String,
        after: Option<Duration>,
    },
}

impl From<rpc::Error> for Failure {
    fn from(error: rpc::Error) -> Self {
        Self::Retry {
            reason: error.to_string(),
            after: None,
        }
    }
}

/// The tokens of one application. Renews them when necessary and gives up if
/// Discord calls a renewed one invalid as well.
pub struct Login<'a, S> {
    client_id: String,
    store: &'a S,
    endpoint: &'a TokenEndpoint,
    held: Option<Held>,
    standing: Standing,
    /// When these tokens were last renewed.
    renewed: Option<Instant>,
}

struct Held {
    tokens: Tokens,
    renew_at: SystemTime,
    /// What the keyring contained when the deck last looked. A new pair has to
    /// get there before it is used, because the previous one may be worthless
    /// from then on.
    stored: Stored,
}

impl Held {
    fn of(stored: Stored) -> Self {
        let tokens = stored.tokens.clone();
        let renew_at = tokens.expires.checked_sub(RENEW_BEFORE);
        Self {
            tokens,
            renew_at: renew_at.unwrap_or(UNIX_EPOCH),
            stored,
        }
    }

    fn renew(&mut self, tokens: Tokens) {
        let now = SystemTime::now();
        let lifetime = tokens.expires.duration_since(now).unwrap_or_default();
        // Short-lived tokens must not be renewed at every attempt.
        let early = RENEW_BEFORE.min(lifetime / 2);
        self.renew_at = tokens.expires - early;
        self.tokens = tokens;
    }

    /// Goes on with the tokens as they are, but not beyond their end.
    fn postpone(&mut self, delay: Duration) {
        let later = SystemTime::now().checked_add(delay);
        self.renew_at = later.map_or(self.tokens.expires, |at| at.min(self.tokens.expires));
    }

    fn is_saved(&self) -> bool {
        self.tokens == self.stored.tokens
    }
}

#[derive(PartialEq, Eq)]
enum Standing {
    Good,
    /// Discord did not accept the access token.
    Rejected,
    /// Renewed for that reason and not accepted yet.
    Renewed,
}

impl<'a, S: Store> Login<'a, S> {
    pub fn new(client_id: String, store: &'a S, endpoint: &'a TokenEndpoint) -> Self {
        Self {
            client_id,
            store,
            endpoint,
            held: None,
            standing: Standing::Good,
            renewed: None,
        }
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// An access token worth trying.
    pub async fn access(&mut self) -> Result<Secret, Failure> {
        let mut held = match self.held.take() {
            Some(held) => held,
            None => Held::of(self.load().await?),
        };
        let result = self.prepare(&mut held).await;
        let access = held.tokens.access.clone();
        self.held = Some(held);
        result.map(|()| access)
    }

    async fn load(&self) -> Result<Stored, Failure> {
        let secret = self.store.get(KIND).await.map_err(keyring_failure)?;
        secret
            .as_ref()
            .and_then(Stored::from_secret)
            // The tokens of another application would only be refused.
            .filter(|stored| {
                let owner = stored.client_id.as_ref();
                owner.is_none_or(|owner| *owner == self.client_id)
            })
            .ok_or_else(|| Failure::NeedsLogin(fl!("discord-not-signed-in")))
    }

    /// Returns whether the user has signed in again meanwhile. Then that login
    /// replaces whatever the deck has.
    async fn catch_up(&mut self, held: &mut Held) -> Result<bool, Failure> {
        let stored = self.load().await?;
        if stored == held.stored {
            return Ok(false);
        }
        *held = Held::of(stored);
        self.standing = Standing::Good;
        self.renewed = None;
        Ok(true)
    }

    fn is_due(&self, held: &Held) -> bool {
        self.standing == Standing::Rejected || SystemTime::now() >= held.renew_at
    }

    /// `ledgedeck setup discord` may store a new login at any time. That one
    /// always wins, so the keyring is asked before each step.
    async fn prepare(&mut self, held: &mut Held) -> Result<(), Failure> {
        if self.is_due(held) {
            self.catch_up(held).await?;
        }
        if self.is_due(held) {
            let refresh = &held.tokens.refresh;
            match self.endpoint.refresh(&self.client_id, refresh).await {
                Ok(tokens) => {
                    held.renew(tokens);
                    self.renewed = Some(Instant::now());
                    if self.standing == Standing::Rejected {
                        self.standing = Standing::Renewed;
                    }
                }
                // The new login may have ended the old one.
                Err(TokenError::Rejected) => {
                    if !self.catch_up(held).await? {
                        return Err(Failure::NeedsLogin(fl!("discord-login-expired")));
                    }
                }
                Err(TokenError::Unavailable {
                    reason,
                    retry_after,
                }) if self.standing != Standing::Rejected
                    && SystemTime::now() < held.tokens.expires =>
                {
                    tracing::warn!("{}", fl!("discord-old-login-holds", reason = reason));
                    held.postpone(RENEW_AGAIN.max(retry_after.unwrap_or_default()));
                }
                Err(TokenError::Unavailable {
                    reason,
                    retry_after,
                }) => {
                    return Err(Failure::Retry {
                        reason,
                        after: retry_after,
                    });
                }
            }
        }
        if !held.is_saved() && !self.catch_up(held).await? {
            let stored = Stored {
                client_id: Some(self.client_id.clone()),
                tokens: held.tokens.clone(),
            };
            let secret = stored.to_secret();
            self.store
                .set(KIND, secret)
                .await
                .map_err(keyring_failure)?;
            held.stored = stored;
        }
        Ok(())
    }

    /// Discord has accepted the access token.
    pub fn accepted(&mut self) {
        self.standing = Standing::Good;
    }

    /// Discord has not accepted the access token, or no longer does. `error` is
    /// how it said so. If it does not blame the token, a new one hardly helps,
    /// and neither does the user.
    pub fn rejected(&mut self, error: &rpc::Error) -> Result<(), Failure> {
        let is_token = error.blames_token();
        let error = error.to_string();
        if is_token {
            if self.standing == Standing::Renewed {
                return Err(Failure::NeedsLogin(fl!(
                    "discord-login-refused",
                    error = error
                )));
            }
        } else if self.renewed.is_some_and(|at| at.elapsed() < RENEW_IN_DOUBT) {
            return Err(Failure::Retry {
                reason: fl!("discord-renewed-login-fails", error = error),
                after: None,
            });
        }
        tracing::warn!("{}", fl!("discord-old-login-fails", error = error));
        self.standing = Standing::Rejected;
        Ok(())
    }
}

fn keyring_failure(error: anyhow::Error) -> Failure {
    let error = format!("{error:#}");
    Failure::Retry {
        reason: fl!("discord-no-access-to-login", error = error),
        after: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example from RFC 7636, appendix B.
    #[test]
    fn the_challenge_belongs_to_the_verifier() {
        let pkce = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(
            pkce.challenge,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let (one, two) = (Pkce::new().unwrap(), Pkce::new().unwrap());
        assert_ne!(one.verifier, two.verifier);
        assert_eq!(one.verifier.expose().len(), 64);
    }

    #[test]
    fn tokens_survive_storing() {
        let tokens = Tokens {
            access: Secret::new("a"),
            refresh: Secret::new("r"),
            expires: UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        };
        for client_id in [None, Some("42".to_owned())] {
            let stored = Stored {
                client_id,
                tokens: tokens.clone(),
            };
            assert_eq!(Stored::from_secret(&stored.to_secret()), Some(stored));
        }
        assert_eq!(Stored::from_secret(&Secret::new("{}")), None);
        assert_eq!(Stored::from_secret(&Secret::new("garbage")), None);
        // Without an application.
        let old = r#"{"access_token":"a","refresh_token":"r","expires_at":1800000000}"#;
        let stored = Stored::from_secret(&Secret::new(old)).unwrap();
        assert_eq!((stored.client_id, stored.tokens), (None, tokens));
    }

    #[test]
    fn debug_shows_no_tokens() {
        let answer =
            json!({ "access_token": "geheim", "refresh_token": "geheim", "expires_in": 1 });
        let tokens = Tokens::from_answer(&answer, None).unwrap();
        assert!(!format!("{tokens:?}").contains("geheim"));
        let pkce = Pkce::new().unwrap();
        assert!(!format!("{pkce:?}").contains(pkce.verifier.expose()));
    }

    #[test]
    fn retry_after_is_given_in_seconds() {
        let read = |text: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(RETRY_AFTER, text.parse().unwrap());
            retry_after(&headers)
        };
        assert_eq!(read("120"), Some(Duration::from_secs(120)));
        assert_eq!(read("1.5"), Some(Duration::from_millis(1500)));
        for unusable in ["-1", "inf", "nan", "Wed, 21 Oct 2026 07:28:00 GMT"] {
            assert_eq!(read(unusable), None, "{unusable}");
        }
    }
}
