//! One connection to Discord: handshake, requests and answers.

use std::fmt;
use std::io;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::Interest;
use tokio::net::UnixStream;
use tokio::time::timeout;

use super::frame::{self, Decoder};
use super::{Voice, VoicePatch};
use crate::fl;
use crate::secrets::Secret;

/// Discord may have several clients running, each with a socket of its own.
const SOCKETS: u8 = 10;
/// Discord lets about two connections a minute through at once and answers the
/// others only every 30 seconds. One attempt has to last until then.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(35);
/// For requests that nobody is waiting for with a finger on the deck.
pub const ANSWER_LIMIT: Duration = Duration::from_secs(10);

pub const VOICE_UPDATE: &str = "VOICE_SETTINGS_UPDATE";
const TOKEN_REVOKED: i64 = 4003;
const INVALID_CLIENT_ID: i64 = 4000;
const INVALID_TOKEN: i64 = 4009;

/// Contains no text from Discord, because that can quote tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotRunning,
    /// Connected, but the handshake gets no answer.
    Blocked,
    NoAnswer,
    Closed {
        code: Option<i64>,
    },
    Refused {
        code: Option<i64>,
        /// The application has no redirect address in the developer portal.
        redirect_missing: bool,
    },
    Socket(io::ErrorKind),
    TooLong,
    /// Not the JSON that was to be expected.
    Unreadable,
}

impl Error {
    /// Discord no longer accepts the access token.
    pub fn is_revoked(&self) -> bool {
        matches!(
            self,
            Self::Closed {
                code: Some(TOKEN_REVOKED)
            }
        )
    }

    /// The access token is to blame, and not something else about the login.
    pub fn blames_token(&self) -> bool {
        let refused = matches!(
            self,
            Self::Refused {
                code: Some(INVALID_TOKEN),
                ..
            }
        );
        refused || self.is_revoked()
    }

    pub fn is_unknown_application(&self) -> bool {
        matches!(
            self,
            Self::Closed {
                code: Some(INVALID_CLIENT_ID)
            }
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRunning => f.write_str(&fl!("discord-not-running")),
            Self::Blocked => f.write_str(&fl!("discord-takes-nobody")),
            Self::NoAnswer => f.write_str(&fl!("discord-silent")),
            Self::Closed { code: Some(code) } => {
                f.write_str(&fl!("discord-closed-code", code = code))
            }
            Self::Closed { code: None } => f.write_str(&fl!("discord-closed")),
            Self::Refused {
                code: Some(code), ..
            } => f.write_str(&fl!("discord-refuses-code", code = code)),
            Self::Refused { code: None, .. } => f.write_str(&fl!("discord-refuses")),
            Self::Socket(kind) => f.write_str(&fl!("discord-disturbed", kind = kind.to_string())),
            Self::TooLong => f.write_str(&fl!("discord-too-long")),
            Self::Unreadable => f.write_str(&fl!("discord-unreadable")),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset => {
                Self::Closed { code: None }
            }
            kind => Self::Socket(kind),
        }
    }
}

pub struct Connection {
    stream: UnixStream,
    decoder: Decoder,
    /// Written by [`receive`](Self::receive), so that nothing else has to wait.
    outgoing: Vec<u8>,
    requests: u64,
}

impl Connection {
    /// Connects to the first Discord that is running. `directory` is normally
    /// `$XDG_RUNTIME_DIR`.
    pub async fn open(directory: &Path) -> Result<Self, Error> {
        for index in 0..SOCKETS {
            let path = directory.join(format!("discord-ipc-{index}"));
            match UnixStream::connect(path).await {
                Ok(stream) => {
                    return Ok(Self {
                        stream,
                        decoder: Decoder::default(),
                        outgoing: Vec::new(),
                        requests: 0,
                    });
                }
                // Too many connections are waiting to be accepted.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    return Err(Error::Blocked);
                }
                // Missing, or left over from a Discord that has ended.
                Err(_) => {}
            }
        }
        Err(Error::NotRunning)
    }

    pub async fn handshake(&mut self, client_id: &str) -> Result<(), Error> {
        let hello = json!({ "v": 1, "client_id": client_id });
        self.queue(frame::HANDSHAKE, hello.to_string().as_bytes());
        let ready = async {
            while self.receive().await?["evt"] != "READY" {}
            Ok(())
        };
        timeout(HANDSHAKE_LIMIT, ready)
            .await
            .unwrap_or(Err(Error::Blocked))
    }

    pub async fn authenticate(&mut self, access: &Secret) -> Result<(), Error> {
        let args = json!({ "access_token": access.expose() });
        self.call(json!({ "cmd": "AUTHENTICATE", "args": args }), ANSWER_LIMIT)
            .await?;
        Ok(())
    }

    /// Reads the voice settings; an incomplete answer is an error.
    pub async fn voice(&mut self) -> Result<Voice, Error> {
        let request = json!({ "cmd": "GET_VOICE_SETTINGS", "args": {} });
        let data = self.call(request, ANSWER_LIMIT).await?;
        match settings(&data) {
            VoicePatch {
                mute: Some(mute),
                deaf: Some(deaf),
            } => Ok(Voice { mute, deaf }),
            _ => Err(Error::Unreadable),
        }
    }

    /// Sends a request and waits for its answer. Everything else that arrives
    /// in the meantime is older than the answer and dropped.
    pub async fn call(&mut self, request: Value, limit: Duration) -> Result<Value, Error> {
        let nonce = self.send(request);
        let answer = async {
            loop {
                let mut message = self.receive().await?;
                if message["nonce"] == *nonce {
                    refusal(&message)?;
                    return Ok(message["data"].take());
                }
            }
        };
        timeout(limit, answer).await.unwrap_or(Err(Error::NoAnswer))
    }

    /// Queues a request and returns the nonce its answer will carry.
    pub fn send(&mut self, mut request: Value) -> String {
        self.requests += 1;
        let nonce = self.requests.to_string();
        request["nonce"] = nonce.clone().into();
        self.queue(frame::FRAME, request.to_string().as_bytes());
        nonce
    }

    fn queue(&mut self, op: u32, body: &[u8]) {
        self.outgoing.extend(frame::encode(op, body));
    }

    /// The next message; meanwhile sends what is queued and answers pings.
    /// Can be cancelled at any time without losing or repeating anything.
    pub async fn receive(&mut self) -> Result<Value, Error> {
        loop {
            while let Some(frame) = self.decoder.take().map_err(|_| Error::TooLong)? {
                match frame.op {
                    frame::FRAME => {
                        return serde_json::from_slice(&frame.body).map_err(|_| Error::Unreadable);
                    }
                    frame::PING => self.queue(frame::PONG, &frame.body),
                    frame::CLOSE => {
                        let reason: Value = serde_json::from_slice(&frame.body).unwrap_or_default();
                        return Err(Error::Closed {
                            code: reason["code"].as_i64(),
                        });
                    }
                    _ => {}
                }
            }
            self.transfer().await?;
        }
    }

    /// Moves whatever the socket is ready for. Only the first line waits.
    async fn transfer(&mut self) -> Result<(), Error> {
        let interest = if self.outgoing.is_empty() {
            Interest::READABLE
        } else {
            Interest::READABLE | Interest::WRITABLE
        };
        let ready = self.stream.ready(interest).await?;
        // Reading comes first: a farewell has to be seen even if Discord no
        // longer takes anything.
        if ready.is_readable() {
            let mut bytes = [0; 4096];
            match self.stream.try_read(&mut bytes) {
                Ok(0) => return Err(Error::Closed { code: None }),
                Ok(count) => {
                    self.decoder.push(&bytes[..count]);
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        if ready.is_writable() && !self.outgoing.is_empty() {
            match self.stream.try_write(&self.outgoing) {
                Ok(count) => {
                    self.outgoing.drain(..count);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

/// An error if the message is an answer that says no.
pub fn refusal(message: &Value) -> Result<(), Error> {
    if message["evt"] != "ERROR" {
        return Ok(());
    }
    let text = message["data"]["message"].as_str().unwrap_or_default();
    Err(Error::Refused {
        code: message["data"]["code"].as_i64(),
        redirect_missing: text.contains("redirect_uri"),
    })
}

/// What a message says about microphone and sound. Discord may leave out both.
pub fn settings(data: &Value) -> VoicePatch {
    VoicePatch {
        mute: data["mute"].as_bool(),
        deaf: data["deaf"].as_bool(),
    }
}
