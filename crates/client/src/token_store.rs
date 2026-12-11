//! The refresh token lives in the OS credential store (Credential Manager, Keychain), never in a
//! file. The access token stays in memory only.
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry, Error};

const SERVICE: &str = "Loomis";

#[derive(Debug, thiserror::Error)]
#[error("credential store: {0}")]
pub struct StoreError(#[from] Error);

pub struct TokenStore {
    entry: Entry,
}

impl TokenStore {
    /// One entry per server, so signing in to staging does not overwrite production.
    pub fn new(store: &Arc<CredentialStore>, server: &str) -> Result<Self, StoreError> {
        Ok(Self {
            entry: Entry::new_in_store(store, SERVICE, server)?,
        })
    }

    pub fn save(&self, refresh_token: &str) -> Result<(), StoreError> {
        Ok(self.entry.set_password(refresh_token)?)
    }

    pub fn load(&self) -> Result<Option<String>, StoreError> {
        match self.entry.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn clear(&self) -> Result<(), StoreError> {
        match self.entry.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}
