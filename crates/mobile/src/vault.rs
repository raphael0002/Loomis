//! The phone's own secret storage, as the credential store the sign-in code expects.
use std::{any::Any, collections::HashMap, sync::Arc};

use keyring_core::{
    CredentialStore, Entry, Error, Result,
    api::{Credential, CredentialApi, CredentialStoreApi},
};

use crate::Host;

struct Vault(Arc<dyn Host>);

pub(crate) fn store(host: Arc<dyn Host>) -> Arc<CredentialStore> {
    Arc::new(Vault(host))
}

impl CredentialStoreApi for Vault {
    fn vendor(&self) -> String {
        "Loomis".into()
    }

    fn id(&self) -> String {
        "phone".into()
    }

    fn build(
        &self,
        service: &str,
        user: &str,
        _modifiers: Option<&HashMap<&str, &str>>,
    ) -> Result<Entry> {
        Ok(Entry::new_with_credential(Arc::new(Secret {
            host: Arc::clone(&self.0),
            key: format!("{service}:{user}"),
        })))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

struct Secret {
    host: Arc<dyn Host>,
    key: String,
}

impl CredentialApi for Secret {
    fn set_secret(&self, secret: &[u8]) -> Result<()> {
        let text = std::str::from_utf8(secret).map_err(|_| Error::BadEncoding(secret.to_vec()))?;
        self.keep(Some(text))
    }

    fn get_secret(&self) -> Result<Vec<u8>> {
        self.host
            .secret(&self.key)
            .map_err(|_| Error::NoStorageAccess("the phone did not open its safe".into()))?
            .map(String::into_bytes)
            .ok_or(Error::NoEntry)
    }

    fn delete_credential(&self) -> Result<()> {
        self.keep(None)
    }

    fn get_credential(&self) -> Result<Option<Arc<Credential>>> {
        Ok(None)
    }

    fn get_specifiers(&self) -> Option<(String, String)> {
        None
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn debug_fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Secret {
    fn keep(&self, value: Option<&str>) -> Result<()> {
        if self.host.keep(&self.key, value) {
            Ok(())
        } else {
            Err(Error::NoStorageAccess(
                "the phone refused to keep a secret".into(),
            ))
        }
    }
}
