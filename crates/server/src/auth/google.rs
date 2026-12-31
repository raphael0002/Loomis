//! Google's account sheet on Android (ADR 0012): the phone brings a statement Google signed for this
//! server (an ID token). It came through the phone, so everything in it is checked here.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use axum::http::{HeaderMap, header::CACHE_CONTROL};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use protocol::{Made, StatementRequest};
use serde::Deserialize;

use super::{
    Audience, AuthError, Claims, Identity, OidcProvider, claims, identity, new_token, unix_now,
};
use crate::files::Signer;

const KEYS: &str = "https://www.googleapis.com/oauth2/v3/certs";
const ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];
/// How a one-time number begins, unlike anything else signed with the same key.
const NUMBER: &str = "sign-in.";
/// How long it is good for.
const NUMBER_SECONDS: u64 = 5 * 60;
/// Longer than Google ever says its keys are good for.
const DAY: Duration = Duration::from_hours(24);

/// Signs in with the statements Google makes for one app of one Google project.
pub struct AccountSheet {
    /// Whom the statement is for: the project's "Web application" client.
    pub(crate) client_id: String,
    /// Who asked for it: its "Android" client, which Google ties to the app's signing key.
    android_client_id: String,
    keys_url: String,
    /// Google's public keys, and until when they are good.
    keys: tokio::sync::Mutex<Option<(Vec<Key>, Instant)>>,
    /// The one-time numbers that signed someone in, with their end.
    // ponytail: this process only; a second server needs them, and the signer's key, in PostgreSQL.
    used: Mutex<HashMap<String, u64>>,
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<Key>,
}

/// An RSA key; one of another kind has no `n` and `e`, and checks nothing.
#[derive(Deserialize)]
struct Key {
    kid: String,
    #[serde(default)]
    n: String,
    #[serde(default)]
    e: String,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
}

impl OidcProvider {
    /// The account in a statement that is genuine, for this server, from our app, and new.
    pub(super) async fn stated(
        &self,
        http: &reqwest::Client,
        signer: &Signer,
        request: &StatementRequest,
    ) -> Result<Identity, AuthError> {
        let sheet = self.sheet.as_ref().ok_or(AuthError::NotConfigured)?;
        let claims = sheet.claims(http, &request.id_token).await?;
        let nonce = claims.nonce.clone();
        let number = match &request.made {
            Some(Made { seed, number }) => {
                self.check_meant(&nonce, seed, number)?;
                number
            }
            None => &nonce,
        };
        // Only now: Google may have taken its time with the keys, and used numbers are forgotten.
        let now = unix_now();
        let verified = claims.email_verified == Some(true);
        let identity = identity(claims, verified, now)?;
        // Last, so that only a statement that signs someone in uses its number up.
        sheet.spend(signer, number, now)?;
        Ok(identity)
    }
}

impl AccountSheet {
    pub fn new(client_id: String, android_client_id: String) -> Self {
        Self {
            client_id,
            android_client_id,
            keys_url: KEYS.into(),
            keys: tokio::sync::Mutex::new(None),
            used: Mutex::new(HashMap::new()),
        }
    }

    /// Takes the keys from `url` instead of Google, as a test gives them.
    #[must_use]
    pub fn at(self, url: &str) -> Self {
        Self {
            keys_url: url.into(),
            ..self
        }
    }

    /// What a statement says that Google made for our app.
    async fn claims(&self, http: &reqwest::Client, statement: &str) -> Result<Claims, AuthError> {
        use AuthError::InvalidIdToken;
        let (content, signature) = statement
            .rsplit_once('.')
            .ok_or(InvalidIdToken("not a JWT"))?;
        let (header, payload) = content.split_once('.').ok_or(InvalidIdToken("not a JWT"))?;
        let header: Header =
            serde_json::from_slice(&decode(header)?).map_err(|_| InvalidIdToken("header"))?;
        if header.alg != "RS256" {
            return Err(InvalidIdToken("algorithm"));
        }
        self.key(http, &header.kid)
            .await?
            .verify(
                &RSA_PKCS1_2048_8192_SHA256,
                content.as_bytes(),
                &decode(signature)?,
            )
            .map_err(|_| InvalidIdToken("signature"))?;

        let claims = claims(payload)?;
        if !ISSUERS.contains(&claims.iss.as_str()) {
            return Err(InvalidIdToken("issuer"));
        }
        if !matches!(&claims.aud, Audience::One(aud) if *aud == self.client_id) {
            return Err(InvalidIdToken("audience"));
        }
        if claims.azp.as_deref() != Some(&self.android_client_id) {
            return Err(InvalidIdToken("authorized party"));
        }
        Ok(claims)
    }

    async fn key(
        &self,
        http: &reqwest::Client,
        id: &str,
    ) -> Result<RsaPublicKeyComponents<Vec<u8>>, AuthError> {
        let mut kept = self.keys.lock().await;
        if kept
            .as_ref()
            .is_none_or(|(_, until)| Instant::now() >= *until)
        {
            *kept = Some(self.fetch(http).await.map_err(|error| {
                tracing::warn!(error = %error.without_url(), "Google's keys not fetched");
                AuthError::Provider
            })?);
        }
        let mut keys = kept.iter().flat_map(|(keys, _)| keys);
        let key = keys
            .find(|key| key.kid == id)
            .ok_or(AuthError::InvalidIdToken("unknown key"))?;
        Ok(RsaPublicKeyComponents {
            n: decode(&key.n)?,
            e: decode(&key.e)?,
        })
    }

    async fn fetch(&self, http: &reqwest::Client) -> reqwest::Result<(Vec<Key>, Instant)> {
        let answer = http.get(&self.keys_url).send().await?.error_for_status()?;
        let until = Instant::now() + max_age(answer.headers());
        let set: KeySet = answer.json().await?;
        Ok((set.keys, until))
    }

    /// Takes a number of ours that is still good and was not used before.
    fn spend(&self, signer: &Signer, number: &str, now: u64) -> Result<(), AuthError> {
        let refused = AuthError::InvalidIdToken("one-time number");
        let Some(end) = signer
            .opened(number)
            .and_then(|text| text.strip_prefix(NUMBER)?.rsplit_once('.')?.1.parse().ok())
            .filter(|end| now < *end)
        else {
            return Err(refused);
        };
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        used.retain(|_, end| now < *end);
        match used.insert(number.to_owned(), end) {
            None => Ok(()),
            Some(_) => Err(refused),
        }
    }
}

/// A one-time number for a statement still to be made. It says itself how long it is good for, so
/// only used ones are kept.
pub(crate) fn new_number(signer: &Signer, now: u64) -> Result<String, AuthError> {
    let end = now.saturating_add(NUMBER_SECONDS);
    Ok(signer.sealed(&format!("{NUMBER}{}.{end}", new_token()?)))
}

fn decode(part: &str) -> Result<Vec<u8>, AuthError> {
    URL_SAFE_NO_PAD
        .decode(part)
        .map_err(|_| AuthError::InvalidIdToken("encoding"))
}

/// How long an answer may be kept; not at all when it does not say.
fn max_age(headers: &HeaderMap) -> Duration {
    headers
        .get(CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value.split(',').find_map(|part| {
                let (name, seconds) = part.trim().split_once('=')?;
                name.eq_ignore_ascii_case("max-age")
                    .then(|| seconds.parse().ok())?
            })
        })
        .map_or(Duration::ZERO, |seconds| {
            Duration::from_secs(seconds).min(DAY)
        })
}

#[cfg(test)]
mod tests;
