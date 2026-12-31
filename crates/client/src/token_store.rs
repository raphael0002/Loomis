//! The refresh token lives in the OS credential store (Credential Manager, Keychain), never in a
//! file. The access token stays in memory only.
use std::{collections::HashMap, sync::Arc};

use keyring_core::{CredentialStore, Entry, Error};

const SERVICE: &str = "Loomis";

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("credential store: {0}")]
    Store(#[from] Error),
    #[error("the system gave no random numbers")]
    Random,
}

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

    /// macOS lets only the build that made an entry open it without asking for a password, and
    /// writing over an entry leaves it with the build that made it. So there a new one takes its
    /// place, and an update asks once instead of at every start and renewal.
    pub fn save(&self, refresh_token: &str) -> Result<(), StoreError> {
        #[cfg(target_os = "macos")]
        let _ = self.clear();
        Ok(self.entry.set_password(refresh_token)?)
    }

    pub fn load(&self) -> Result<Option<String>, StoreError> {
        let token = self.read()?;
        #[cfg(target_os = "macos")]
        if let Some(token) = &token {
            let _ = self.save(token);
        }
        Ok(token)
    }

    /// What is kept, which stays where it is: for a moment `load` has none on macOS.
    pub(crate) fn read(&self) -> Result<Option<String>, StoreError> {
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

/// Deletes every sign-in Loomis keeps on this computer, of every profile and server.
pub fn forget_sign_ins(store: &Arc<CredentialStore>) -> Result<(), StoreError> {
    forget(store, SERVICE)
}

fn forget(store: &Arc<CredentialStore>, service: &str) -> Result<(), StoreError> {
    for entry in Entry::search_in_store(store, &HashMap::new())? {
        let ours = entry.get_specifiers();
        if ours.is_some_and(|(of, _)| of == service) {
            entry.delete_credential()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
