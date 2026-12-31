//! The token as the keyring has it: together with the address it was entered for.

use reqwest::Url;
use serde_json::{Value, json};

use super::KIND;
use crate::secrets::{Secret, Store};

/// Whoever changes the configuration must not get the token by naming an address of
/// their own. So it only comes out of here for the right one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    /// That of the WebSocket: scheme, host, port and path all count.
    address: Url,
    token: Secret,
}

impl Login {
    /// `address` is what [`websocket_url`](super::protocol::websocket_url) returns.
    pub fn new(address: Url, token: Secret) -> Self {
        Self { address, token }
    }

    /// `None` if there is no login. A token that does not say where it belongs is
    /// none.
    pub async fn read<S: Store>(store: &S) -> anyhow::Result<Option<Self>> {
        let secret = store.get(KIND).await?;
        Ok(secret.as_ref().and_then(Self::from_secret))
    }

    /// `None` if the token was entered for another address.
    pub fn for_address(&self, address: &Url) -> Option<&Secret> {
        (self.address == *address).then_some(&self.token)
    }

    pub fn to_secret(&self) -> Secret {
        let stored = json!({
            "address": self.address.as_str(),
            "token": self.token.expose(),
        });
        Secret::new(stored.to_string())
    }

    pub fn from_secret(secret: &Secret) -> Option<Self> {
        let stored: Value = serde_json::from_str(secret.expose()).ok()?;
        Some(Self {
            address: Url::parse(stored["address"].as_str()?).ok()?,
            token: Secret::new(stored["token"].as_str()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hass::protocol::websocket_url;

    fn login(address: &str) -> Login {
        Login::new(websocket_url(address).unwrap(), Secret::new("geheim"))
    }

    fn fits(entered: &str, configured: &str) -> bool {
        // As it comes back from the keyring.
        let login = Login::from_secret(&login(entered).to_secret()).unwrap();
        let token = login.for_address(&websocket_url(configured).unwrap());
        assert!(token.is_none_or(|token| token.expose() == "geheim"));
        token.is_some()
    }

    #[test]
    fn the_same_address_may_be_written_differently() {
        for (entered, configured) in [
            ("http://ha.local:8123", "http://ha.local:8123/"),
            ("http://ha.local:8123", " HTTP://HA.Local:8123//"),
            ("http://ha.local", "http://ha.local:80"),
            ("https://ha.example.org:443", "https://ha.example.org"),
            ("https://example.org/ha/", "https://example.org/ha"),
            ("http://[::1]:8123", "http://[0:0:0:0:0:0:0:1]:8123"),
        ] {
            assert!(fits(entered, configured), "{entered} {configured}");
            assert!(fits(configured, entered), "{configured} {entered}");
        }
    }

    #[test]
    fn everything_else_is_another_address() {
        for (one, other) in [
            // The token would travel in the clear.
            ("https://ha.local", "http://ha.local"),
            ("https://ha.local:8123", "http://ha.local:8123"),
            ("https://ha.local", "http://ha.local:443"),
            ("http://ha.local:8123", "http://ha.local:8124"),
            ("http://ha.local:8123", "http://ha.local"),
            ("http://ha.local", "http://ha.local.example.org"),
            ("http://ha.local", "http://ha"),
            ("http://127.0.0.1:8123", "http://localhost:8123"),
            ("https://example.org/ha", "https://example.org"),
            ("https://example.org/ha", "https://example.org/HA"),
        ] {
            assert!(!fits(one, other), "{one} {other}");
            assert!(!fits(other, one), "{other} {one}");
        }
    }

    #[test]
    fn what_does_not_say_where_it_belongs_is_no_login() {
        for entry in [
            "",
            "geheim",
            "123",
            "null",
            "\"geheim\"",
            "[\"http://ha\", \"geheim\"]",
            "{}",
            r#"{"token":"geheim"}"#,
            r#"{"address":"ws://ha/api/websocket"}"#,
            r#"{"address":null,"token":"geheim"}"#,
            r#"{"address":"","token":"geheim"}"#,
            r#"{"address":"ha.local","token":"geheim"}"#,
        ] {
            assert_eq!(Login::from_secret(&Secret::new(entry)), None, "{entry}");
        }
    }

    #[test]
    fn debug_shows_no_token() {
        let shown = format!("{:?}", login("http://ha.local"));
        assert!(!shown.contains("geheim"), "{shown}");
    }
}
