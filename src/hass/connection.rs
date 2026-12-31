//! One connection to Home Assistant: login, requests and answers.

use std::fmt;
use std::io;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::Url;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, client_async_tls_with_config};

use super::protocol::clean;
use crate::fl;
use crate::secrets::Secret;

/// For each step of connecting and for every answer somebody waits for.
const LIMIT: Duration = Duration::from_secs(10);
/// Longer messages end the connection.
const MAX_MESSAGE: usize = 8 * 1024 * 1024;

/// Never contains what has been sent, because that can be the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Unreachable(io::ErrorKind),
    /// The address answers, but not like Home Assistant.
    NotHomeAssistant {
        status: Option<u16>,
    },
    /// The encryption fails, most often because of the certificate.
    Tls,
    TokenRejected,
    NoAnswer,
    Closed,
    Socket(io::ErrorKind),
    TooLong,
    /// Not the JSON that was to be expected.
    Unreadable,
    Refused(Refusal),
}

/// Home Assistant's own words for a request that it has not carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub message: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(kind) => {
                f.write_str(&fl!("hass-unavailable", kind = kind.to_string()))
            }
            Self::NotHomeAssistant {
                status: Some(status),
            } => f.write_str(&fl!("hass-somebody-else-status", status = status)),
            Self::NotHomeAssistant { status: None } => f.write_str(&fl!("hass-somebody-else")),
            Self::Tls => f.write_str(&fl!("hass-no-encryption")),
            Self::TokenRejected => f.write_str(&fl!("hass-rejects-token")),
            Self::NoAnswer => f.write_str(&fl!("hass-silent")),
            Self::Closed => f.write_str(&fl!("hass-closed")),
            Self::Socket(kind) => f.write_str(&fl!("hass-disturbed", kind = kind.to_string())),
            Self::TooLong => f.write_str(&fl!("hass-too-long")),
            Self::Unreadable => f.write_str(&fl!("hass-unreadable")),
            Self::Refused(refusal) => {
                f.write_str(&fl!("hass-refuses", refusal = refusal.to_string()))
            }
        }
    }
}

impl std::error::Error for Error {}

/// For a connection that has been established.
impl From<tungstenite::Error> for Error {
    fn from(error: tungstenite::Error) -> Self {
        use tungstenite::Error as Ws;
        match error {
            Ws::ConnectionClosed | Ws::AlreadyClosed => Self::Closed,
            Ws::Io(error) => match error.kind() {
                io::ErrorKind::BrokenPipe
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::UnexpectedEof => Self::Closed,
                kind => Self::Socket(kind),
            },
            Ws::Capacity(_) => Self::TooLong,
            Ws::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake) => {
                Self::Closed
            }
            _ => Self::Unreadable,
        }
    }
}

/// While the connection is being established.
fn handshake_error(error: tungstenite::Error) -> Error {
    match error {
        tungstenite::Error::Http(response) => Error::NotHomeAssistant {
            status: Some(response.status().as_u16()),
        },
        // How the TLS library reports whatever it does not like.
        tungstenite::Error::Io(error) if error.kind() == io::ErrorKind::InvalidData => Error::Tls,
        error @ tungstenite::Error::Io(_) => error.into(),
        _ => Error::NotHomeAssistant { status: None },
    }
}

pub struct Connection {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    /// As Home Assistant gives it.
    version: String,
    requests: u64,
}

impl Connection {
    /// `url` is that of the WebSocket. Returns once Home Assistant asks for
    /// the login.
    pub async fn open(url: &Url) -> Result<Self, Error> {
        let host = url.host_str().unwrap_or_default();
        // Without the brackets around an IPv6 address.
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let port = url.port_or_known_default().unwrap_or_default();
        let stream = timeout(LIMIT, TcpStream::connect((host, port)))
            .await
            .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
            .map_err(|error| Error::Unreachable(error.kind()))?;
        // A swipe consists of many small messages.
        let _ = stream.set_nodelay(true);

        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let handshake = client_async_tls_with_config(url.as_str(), stream, Some(config), None);
        let (socket, _) = timeout(LIMIT, handshake)
            .await
            .map_err(|_| Error::NoAnswer)?
            .map_err(handshake_error)?;
        let mut connection = Self {
            socket,
            version: String::new(),
            requests: 0,
        };
        let hello = within_limit(connection.receive()).await?;
        if hello["type"] != "auth_required" {
            return Err(Error::NotHomeAssistant { status: None });
        }
        connection.version = clean(hello["ha_version"].as_str().unwrap_or_default());
        Ok(connection)
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub async fn authenticate(&mut self, token: &Secret) -> Result<(), Error> {
        self.write(json!({ "type": "auth", "access_token": token.expose() }))
            .await?;
        let answer = async {
            loop {
                match self.receive().await?["type"].as_str() {
                    Some("auth_ok") => return Ok(()),
                    Some("auth_invalid") => return Err(Error::TokenRejected),
                    _ => {}
                }
            }
        };
        within_limit(answer).await
    }

    /// Sends a request and waits for its result. Everything else that arrives
    /// in the meantime is dropped.
    pub async fn call(&mut self, request: Value) -> Result<Value, Error> {
        let id = self.send(request).await?;
        let result = async {
            loop {
                let mut message = self.receive().await?;
                if message["type"] == "result" && message["id"] == id {
                    refusal(&message).map_err(Error::Refused)?;
                    return Ok(message["result"].take());
                }
            }
        };
        within_limit(result).await
    }

    /// Follows these entities and returns the number that their events carry,
    /// with the first event, which contains all of them.
    pub async fn subscribe(&mut self, entities: &[&str]) -> Result<(u64, Value), Error> {
        let request = json!({ "type": "subscribe_entities", "entity_ids": entities });
        let id = self.send(request).await?;
        let first = async {
            loop {
                let mut message = self.receive().await?;
                if message["id"] == id {
                    refusal(&message).map_err(Error::Refused)?;
                    if message["type"] == "event" {
                        return Ok((id, message["event"].take()));
                    }
                }
            }
        };
        within_limit(first).await
    }

    /// Hangs up without delivering what is still on the way. Otherwise the
    /// system would go on trying for minutes, and a command could get through
    /// when nobody expects it any more.
    pub fn abandon(self) {
        let stream = match self.socket.get_ref() {
            MaybeTlsStream::Plain(stream) => stream,
            MaybeTlsStream::Rustls(stream) => stream.get_ref().0,
            _ => return,
        };
        // Fails only if the connection is gone already.
        let _ = stream.set_zero_linger();
    }

    /// Returns the number that the answer will carry.
    pub async fn send(&mut self, mut request: Value) -> Result<u64, Error> {
        self.requests += 1;
        request["id"] = self.requests.into();
        self.write(request).await?;
        Ok(self.requests)
    }

    async fn write(&mut self, message: Value) -> Result<(), Error> {
        let sending = self.socket.send(Message::text(message.to_string()));
        within_limit(async { Ok(sending.await?) }).await
    }

    /// The next message. Can be cancelled without losing anything.
    pub async fn receive(&mut self) -> Result<Value, Error> {
        loop {
            match self.socket.next().await.ok_or(Error::Closed)?? {
                Message::Text(text) => {
                    return serde_json::from_str(&text).map_err(|_| Error::Unreadable);
                }
                Message::Close(_) => return Err(Error::Closed),
                _ => {}
            }
        }
    }
}

async fn within_limit<T>(step: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
    timeout(LIMIT, step).await.unwrap_or(Err(Error::NoAnswer))
}

/// An error if the message is a result that says no.
pub fn refusal(message: &Value) -> Result<(), Refusal> {
    if message["type"] != "result" || message["success"] == true {
        return Ok(());
    }
    let text = |key: &str| clean(message["error"][key].as_str().unwrap_or_default());
    Err(Refusal {
        code: text("code"),
        message: text("message"),
    })
}
