//! Access data, kept in the Secret Service and nowhere else.

use std::fmt;
use std::future::Future;

use anyhow::{Context, bail};
use oo7::dbus::{Collection, Service};

use crate::fl;

/// Text that must not appear in logs, messages or the configuration.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Only for handing it to where it belongs.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Where secrets are kept, one per `kind`. A store that cannot be read is an
/// error and not the same as a missing secret.
pub trait Store: Send + Sync {
    fn get(&self, kind: &str) -> impl Future<Output = anyhow::Result<Option<Secret>>> + Send;
    fn set(&self, kind: &str, value: Secret) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Without such a secret there is nothing to do.
    fn delete(&self, kind: &str) -> impl Future<Output = anyhow::Result<()>> + Send;
}

/// The user's default keyring.
#[derive(Debug)]
pub struct Keyring {
    may_ask: bool,
}

impl Keyring {
    /// Treats a locked keyring as an error, because nobody expects a password
    /// prompt from a program in the background.
    pub fn unattended() -> Self {
        Self { may_ask: false }
    }

    /// Lets the desktop ask for the password of a locked keyring.
    pub fn interactive() -> Self {
        Self { may_ask: true }
    }

    async fn open(&self) -> anyhow::Result<Collection> {
        let service = Service::new()
            .await
            .with_context(|| fl!("keyring-unavailable"))?;
        let collection = service
            .with_alias(Service::DEFAULT_COLLECTION)
            .await
            .with_context(|| fl!("keyring-unavailable"))?
            .with_context(|| fl!("keyring-no-default"))?;
        if locked(&collection).await? {
            if !self.may_ask {
                bail!(fl!("keyring-locked"));
            }
            collection
                .unlock(None)
                .await
                .with_context(|| fl!("keyring-not-unlocked"))?;
            if locked(&collection).await? {
                bail!(fl!("keyring-not-unlocked"));
            }
        }
        Ok(collection)
    }
}

async fn locked(collection: &Collection) -> anyhow::Result<bool> {
    collection
        .is_locked()
        .await
        .with_context(|| fl!("keyring-silent"))
}

fn attributes(kind: &str) -> [(&'static str, &str); 2] {
    [("application", "ledgedeck"), ("kind", kind)]
}

impl Store for Keyring {
    async fn get(&self, kind: &str) -> anyhow::Result<Option<Secret>> {
        let items = self
            .open()
            .await?
            .search_items(&attributes(kind))
            .await
            .with_context(|| fl!("keyring-no-search"))?;
        let Some(item) = items.first() else {
            return Ok(None);
        };
        let secret = item
            .secret()
            .await
            .with_context(|| fl!("keyring-keeps-entry"))?;
        let text = secret.as_str().with_context(|| fl!("keyring-not-text"))?;
        Ok(Some(Secret::new(text)))
    }

    async fn set(&self, kind: &str, value: Secret) -> anyhow::Result<()> {
        self.open()
            .await?
            .create_item(
                &format!("LedgeDeck ({kind})"),
                &attributes(kind),
                value.expose(),
                true,
                None,
            )
            .await
            .with_context(|| fl!("keyring-refuses-entry"))?;
        Ok(())
    }

    async fn delete(&self, kind: &str) -> anyhow::Result<()> {
        let items = self
            .open()
            .await?
            .search_items(&attributes(kind))
            .await
            .with_context(|| fl!("keyring-no-search"))?;
        for item in items {
            item.delete(None)
                .await
                .with_context(|| fl!("keyring-not-deleted"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_secret() {
        let secret = Secret::new("hunter2");
        assert_eq!(format!("{secret:?}"), "***");
        assert_eq!(format!("{:#?}", Some(&secret)), "Some(\n    ***,\n)");
        assert_eq!(secret.expose(), "hunter2");
    }
}
