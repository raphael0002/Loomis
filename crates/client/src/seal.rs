//! Seals what the offline copy holds, so that its file says nothing to whoever gets hold of it. The
//! key is kept where the sign-in is: in the system's own safe.
use std::sync::Arc;

use aws_lc_rs::{
    aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey},
    rand,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use keyring_core::CredentialStore;

use crate::{StoreError, TokenStore};

const KEY_LEN: usize = 32;

/// It was sealed with another key, or changed.
#[derive(Debug, thiserror::Error)]
#[error("what is kept offline cannot be read")]
pub struct Unreadable;

pub struct Seal(RandomizedNonceKey);

impl Seal {
    /// The key of `profile`, made at the first start. An error means that the safe did not answer: a
    /// new key then would make unreadable what is kept.
    pub fn of(store: &Arc<CredentialStore>, profile: &str) -> Result<Self, StoreError> {
        let entry = TokenStore::new(store, &format!("offline:{profile}"))?;
        let kept = entry.read()?.and_then(|kept| STANDARD.decode(kept).ok());
        if let Some(seal) = kept.and_then(|key| Self::with(&key)) {
            return Ok(seal);
        }
        let mut key = [0; KEY_LEN];
        rand::fill(&mut key).map_err(|_| StoreError::Random)?;
        entry.save(&STANDARD.encode(key))?;
        Self::with(&key).ok_or(StoreError::Random)
    }

    fn with(key: &[u8]) -> Option<Self> {
        RandomizedNonceKey::new(&AES_256_GCM, key).ok().map(Self)
    }

    /// `plain` as only this key opens it: a number used once, then the rest.
    pub(crate) fn close(&self, plain: Vec<u8>) -> Result<Vec<u8>, Unreadable> {
        let mut sealed = plain;
        let nonce = (self.0)
            .seal_in_place_append_tag(Aad::empty(), &mut sealed)
            .map_err(|_| Unreadable)?;
        sealed.splice(0..0, *nonce.as_ref());
        Ok(sealed)
    }

    pub(crate) fn open(&self, mut sealed: Vec<u8>) -> Result<Vec<u8>, Unreadable> {
        let (nonce, body) = sealed.split_at_mut_checked(NONCE_LEN).ok_or(Unreadable)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| Unreadable)?;
        let plain = (self.0)
            .open_in_place(nonce, Aad::empty(), body)
            .map_err(|_| Unreadable)?;
        Ok(plain.to_vec())
    }
}

#[cfg(test)]
mod tests;
