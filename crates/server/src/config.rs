//! Configuration from environment variables. Never logged: it holds the database password and
//! the Google client secret.
use std::net::SocketAddr;

use crate::auth::OidcProvider;

pub struct Config {
    pub database_url: String,
    pub listen: SocketAddr,
    /// Google sign-in; off unless both `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` are set.
    pub google: Option<OidcProvider>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("{0} is not valid")]
    Invalid(&'static str),
}

const DEFAULT_LISTEN: &str = "127.0.0.1:8080";

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let database_url = get("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?;
        let listen = get("LOOMIS_LISTEN")
            .as_deref()
            .unwrap_or(DEFAULT_LISTEN)
            .parse()
            .map_err(|_| ConfigError::Invalid("LOOMIS_LISTEN"))?;
        let google = match (get("GOOGLE_CLIENT_ID"), get("GOOGLE_CLIENT_SECRET")) {
            (Some(id), Some(secret)) => Some(OidcProvider::google(id, secret)),
            (None, None) => None,
            (Some(_), None) => return Err(ConfigError::Missing("GOOGLE_CLIENT_SECRET")),
            (None, Some(_)) => return Err(ConfigError::Missing("GOOGLE_CLIENT_ID")),
        };
        Ok(Self {
            database_url,
            listen,
            google,
        })
    }
}

#[cfg(test)]
mod tests;
