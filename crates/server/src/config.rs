//! Configuration from environment variables. Never logged: it holds the database
//! password, the sign-in client secrets, the Firebase key and `LiveKit`'s secret.
use std::{net::SocketAddr, path::PathBuf};

use reqwest::Url;

use crate::{
    auth::{AccountSheet, OidcProvider},
    files::SpaceLimits,
    push::Firebase,
    voice::LiveKit,
};

pub struct Config {
    pub database_url: String,
    pub listen: SocketAddr,
    /// Google sign-in; off unless both `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` are set. Our
    /// Android app shows Google's account sheet once `GOOGLE_APP_CLIENT_ID` and
    /// `GOOGLE_ANDROID_CLIENT_ID` are set too, else the browser.
    pub google: Option<OidcProvider>,
    /// Microsoft sign-in; off unless `MICROSOFT_CLIENT_ID` is set. Without
    /// `MICROSOFT_CLIENT_SECRET` it is a public client (PKCE only). `MICROSOFT_TENANT` defaults
    /// to `common`.
    pub microsoft: Option<OidcProvider>,
    /// GitHub sign-in; off unless `GITHUB_CLIENT_ID` is set. `GITHUB_REDIRECT_URL` is the
    /// exact callback registered there, which the desktop then reuses.
    pub github: Option<OidcProvider>,
    /// Phone notifications; off unless `FIREBASE_SERVICE_ACCOUNT` holds the content of the
    /// project's key file, as it is or in base64.
    pub firebase: Option<Firebase>,
    /// Voice channels; off unless `LIVEKIT_URL`, where the apps connect, `LIVEKIT_API_URL`, where
    /// this server asks, `LIVEKIT_KEY` and `LIVEKIT_SECRET` are all set.
    pub livekit: Option<LiveKit>,
    /// The folder for what is in files, `LOOMIS_FILES_DIR`; without it they are kept in the
    /// database.
    pub files_dir: Option<PathBuf>,
    /// How much files may take: `LOOMIS_WORKSPACE_GB` and `LOOMIS_DATABASE_GB`.
    pub file_limits: SpaceLimits,
    /// `LOOMIS_SECRET_KEY`: encrypts what makes people's six-digit codes. Without it no workspace
    /// can ask for a second step.
    pub secret_key: Option<String>,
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

    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        // systemd env files list every key; a blank one means "not set", not "set to nothing".
        let get = |key: &str| lookup(key).filter(|value| !value.is_empty());
        let gigabytes = |key: &'static str| {
            let read = |value: String| {
                (value.parse::<i64>().ok())
                    .filter(|size| *size > 0)
                    .and_then(|size| size.checked_mul(1024 * 1024 * 1024))
                    .ok_or(ConfigError::Invalid(key))
            };
            get(key).map(read).transpose()
        };
        if get("RESEND_API_KEY").is_some() && get("LOOMIS_PUBLIC_URL").is_none() {
            tracing::warn!("LOOMIS_PUBLIC_URL is not set: invite links in mail will not open");
        }
        let origin = get("LOOMIS_PUBLIC_URL")
            .and_then(|url| Url::parse(&url).ok())
            .filter(|url| matches!(url.scheme(), "https" | "http"))
            .map(|url| url.origin().ascii_serialization());
        if origin.is_none() {
            tracing::warn!(
                "LOOMIS_PUBLIC_URL is not an address such as https://loomis.example.com: \
                 sign-ins that another server passes on are not told apart"
            );
        }
        let database_url = get("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?;
        let listen: SocketAddr = get("LOOMIS_LISTEN")
            .as_deref()
            .unwrap_or(DEFAULT_LISTEN)
            .parse()
            .map_err(|_| ConfigError::Invalid("LOOMIS_LISTEN"))?;
        let mut google = match (get("GOOGLE_CLIENT_ID"), get("GOOGLE_CLIENT_SECRET")) {
            (Some(id), Some(secret)) => Some(OidcProvider::google(id, secret)),
            (None, None) => None,
            (Some(_), None) => return Err(ConfigError::Missing("GOOGLE_CLIENT_SECRET")),
            (None, Some(_)) => return Err(ConfigError::Missing("GOOGLE_CLIENT_ID")),
        };
        let app = (get("GOOGLE_APP_CLIENT_ID"), get("GOOGLE_ANDROID_CLIENT_ID"));
        match (app, &mut google) {
            ((Some(app), Some(android)), Some(google)) => {
                google.sheet = Some(AccountSheet::new(app, android));
            }
            ((None, None), _) => {}
            _ => tracing::warn!(
                "not every GOOGLE setting is set: phones sign in with Google in the browser"
            ),
        }
        let github = match (get("GITHUB_CLIENT_ID"), get("GITHUB_CLIENT_SECRET")) {
            (Some(id), secret) => {
                Some(OidcProvider::github(id, secret, get("GITHUB_REDIRECT_URL")))
            }
            (None, None) => None,
            (None, Some(_)) => return Err(ConfigError::Missing("GITHUB_CLIENT_ID")),
        };
        let microsoft = match (get("MICROSOFT_CLIENT_ID"), get("MICROSOFT_CLIENT_SECRET")) {
            (Some(id), secret) => {
                let tenant = get("MICROSOFT_TENANT").unwrap_or_else(|| "common".into());
                if !OidcProvider::valid_tenant(&tenant) {
                    return Err(ConfigError::Invalid("MICROSOFT_TENANT"));
                }
                Some(OidcProvider::microsoft(id, secret, &tenant))
            }
            (None, None) => None,
            (None, Some(_)) => return Err(ConfigError::Missing("MICROSOFT_CLIENT_ID")),
        };
        let firebase = get("FIREBASE_SERVICE_ACCOUNT")
            .map(|key| {
                Firebase::from_key(&key).ok_or(ConfigError::Invalid("FIREBASE_SERVICE_ACCOUNT"))
            })
            .transpose()?;
        #[cfg(feature = "dev-oidc")]
        let google = match get("DEV_OIDC_URL") {
            Some(url) if google.is_none() && listen.ip().is_loopback() => {
                let provider =
                    OidcProvider::dev(&url).ok_or(ConfigError::Invalid("DEV_OIDC_URL"))?;
                tracing::warn!(%url, "dev sign-in is on: whoever the local provider names signs in");
                Some(provider)
            }
            Some(_) => return Err(ConfigError::Invalid("DEV_OIDC_URL")),
            None => google,
        };
        let here = |provider| OidcProvider {
            origin: origin.clone(),
            ..provider
        };
        Ok(Self {
            database_url,
            listen,
            google: google.map(here),
            microsoft: microsoft.map(here),
            github: github.map(here),
            firebase,
            livekit: livekit(get)?,
            files_dir: get("LOOMIS_FILES_DIR").map(PathBuf::from),
            file_limits: SpaceLimits {
                workspace: gigabytes("LOOMIS_WORKSPACE_GB")?,
                database: gigabytes("LOOMIS_DATABASE_GB")?,
            },
            secret_key: get("LOOMIS_SECRET_KEY"),
        })
    }
}

fn livekit(get: impl Fn(&str) -> Option<String>) -> Result<Option<LiveKit>, ConfigError> {
    let settings = [
        "LIVEKIT_URL",
        "LIVEKIT_API_URL",
        "LIVEKIT_KEY",
        "LIVEKIT_SECRET",
    ];
    match settings.map(get) {
        [Some(url), Some(api), Some(key), Some(secret)] => LiveKit::new(&url, &api, key, secret)
            .ok_or(ConfigError::Invalid("LIVEKIT_URL or LIVEKIT_API_URL"))
            .map(Some),
        [None, None, None, None] => Ok(None),
        _ => {
            tracing::warn!("not every LIVEKIT setting is set: there are no voice channels");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests;
