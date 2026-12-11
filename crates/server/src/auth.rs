//! Sign-in (ADR 0004): code exchange with the provider, ID-token checks, account linking and
//! Loomis sessions. Only SHA-256 hashes of Loomis tokens are stored.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::{UserId, WorkspaceId};
use protocol::{Me, MyWorkspace, Provider, SignInRequest, Tokens};
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    db::{self, DbError},
    sync::Hub,
};

const ACCESS_SECONDS: i32 = 15 * 60;
const REFRESH_SECONDS: i32 = 30 * 24 * 60 * 60;
/// Refreshing slides the 30 days, but a session never outlives this, counted from sign-in.
const SESSION_DAYS: i32 = 90;
/// Dead sessions stay this long, so a late reuse of a stolen token is still logged as one.
const PURGE_AFTER_DAYS: i32 = 7;
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_DEVICE_NAME: usize = 100;

/// An OIDC provider the server exchanges authorization codes with.
pub struct OidcProvider {
    pub authorize_url: String,
    pub token_url: String,
    pub issuers: Vec<String>,
    pub client_id: String,
    pub client_secret: String,
}

impl OidcProvider {
    pub fn google(client_id: String, client_secret: String) -> Self {
        Self {
            authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            issuers: vec![
                "https://accounts.google.com".into(),
                "accounts.google.com".into(),
            ],
            client_id,
            client_secret,
        }
    }

    /// A stand-in identity provider on this machine, for development without a Google client.
    /// `None` unless `base` is plain http on a loopback address.
    #[cfg(feature = "dev-oidc")]
    pub(crate) fn dev(base: &str) -> Option<Self> {
        let url = reqwest::Url::parse(base).ok()?;
        let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
        if url.scheme() != "http"
            || !loopback
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let base = base.trim_end_matches('/');
        Some(Self {
            authorize_url: format!("{base}/authorize"),
            token_url: format!("{base}/token"),
            issuers: vec![base.to_owned()],
            client_id: "loomis-dev".into(),
            client_secret: "loomis-dev".into(),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum AuthError {
    #[error("sign-in is not configured")]
    NotConfigured,
    #[error("bad request: {0}")]
    BadRequest(&'static str),
    #[error("id token rejected: {0}")]
    InvalidIdToken(&'static str),
    #[error("the provider refused the code")]
    CodeRejected,
    #[error("the provider is unreachable or misbehaving")]
    Provider,
    #[error("no invited account for this email")]
    NotInvited,
    #[error("not a member of this workspace")]
    NotMember,
    #[error("not signed in")]
    Unauthorized,
    #[error("system random source failed")]
    Random,
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<sqlx::Error> for AuthError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

/// The provider account behind a verified ID token.
#[derive(Debug)]
pub(crate) struct Identity {
    pub(crate) subject: String,
    pub(crate) email: String,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    azp: Option<String>,
    exp: u64,
    nonce: String,
    sub: String,
    email: String,
    email_verified: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
}

#[derive(Deserialize)]
struct TokenError {
    error: String,
}

/// Checks the claims of an ID token received straight from the provider's token endpoint.
/// The signature is not checked: TLS to the provider plus the client secret authenticate it
/// (OIDC Core 3.1.3.7 step 6).
pub(crate) fn verify_id_token(
    token: &str,
    provider: &OidcProvider,
    nonce: &str,
    now: u64,
) -> Result<Identity, AuthError> {
    use AuthError::InvalidIdToken;
    let mut parts = token.split('.');
    let (Some(_), Some(payload), Some(_), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(InvalidIdToken("not a JWT"));
    };
    let payload = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| InvalidIdToken("encoding"))?;
    let claims: Claims = serde_json::from_slice(&payload).map_err(|_| InvalidIdToken("claims"))?;
    if !provider.issuers.contains(&claims.iss) {
        return Err(InvalidIdToken("issuer"));
    }
    let audience = match &claims.aud {
        Audience::One(aud) => *aud == provider.client_id,
        Audience::Many(auds) => auds.contains(&provider.client_id) && claims.azp.is_some(),
    };
    let presenter = claims
        .azp
        .as_ref()
        .is_none_or(|azp| *azp == provider.client_id);
    if !audience || !presenter {
        return Err(InvalidIdToken("audience"));
    }
    if claims.exp <= now {
        return Err(InvalidIdToken("expired"));
    }
    if claims.nonce != nonce {
        return Err(InvalidIdToken("nonce"));
    }
    if !claims.email_verified {
        return Err(InvalidIdToken("email not verified"));
    }
    if claims.sub.is_empty() || claims.sub.len() > 255 {
        return Err(InvalidIdToken("subject"));
    }
    Ok(Identity {
        subject: claims.sub,
        email: claims.email.to_lowercase(),
    })
}

/// Only `http://127.0.0.1:<port>/callback` (RFC 8252 loopback) may receive codes. Returns the
/// parsed form, which is what gets forwarded: parsing drops tabs and newlines.
pub(crate) fn check_redirect(uri: &str) -> Result<Url, AuthError> {
    let url = Url::parse(uri).map_err(|_| AuthError::BadRequest("redirect_uri"))?;
    let loopback = url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some()
        && url.path() == "/callback"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    if loopback {
        Ok(url)
    } else {
        Err(AuthError::BadRequest("redirect_uri"))
    }
}

pub(crate) fn new_token() -> Result<String, AuthError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::Random)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub(crate) fn http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(PROVIDER_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
}

pub(crate) async fn sign_in(
    pool: &PgPool,
    http: &reqwest::Client,
    provider: &OidcProvider,
    request: SignInRequest,
) -> Result<Tokens, AuthError> {
    let redirect_uri = check_redirect(&request.redirect_uri)?;
    // RFC 7636 4.1: 43..=128 unreserved characters.
    let verifier = &request.code_verifier;
    let unreserved = |c: u8| c.is_ascii_alphanumeric() || b"-._~".contains(&c);
    if !(43..=128).contains(&verifier.len()) || !verifier.bytes().all(unreserved) {
        return Err(AuthError::BadRequest("code_verifier"));
    }
    let device = &request.device_name;
    if device.chars().count() > MAX_DEVICE_NAME || device.chars().any(char::is_control) {
        return Err(AuthError::BadRequest("device_name"));
    }
    let form = [
        ("grant_type", "authorization_code"),
        ("code", &request.code),
        ("code_verifier", verifier),
        ("redirect_uri", redirect_uri.as_str()),
        ("client_id", &provider.client_id),
        ("client_secret", &provider.client_secret),
    ];
    let response = http
        .post(&provider.token_url)
        .form(&form)
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(error = %error.without_url(), "provider token request failed");
            AuthError::Provider
        })?;
    let status = response.status();
    if !status.is_success() {
        // invalid_grant: the code expired, was used, or does not match the verifier.
        let refused = response
            .json::<TokenError>()
            .await
            .is_ok_and(|e| e.error == "invalid_grant");
        tracing::warn!(%status, refused, "provider did not accept the code");
        return Err(if refused {
            AuthError::CodeRejected
        } else {
            AuthError::Provider
        });
    }
    let body: TokenResponse = response.json().await.map_err(|_| AuthError::Provider)?;
    let identity = verify_id_token(&body.id_token, provider, &request.nonce, unix_now())?;
    let user = link_user(pool, request.provider, &identity).await?;
    create_session(pool, user, &request.device_name).await
}

/// A known provider account signs straight in; otherwise its verified email must belong to an
/// invited user without an account at this provider yet, and the account is linked to them.
async fn link_user(
    pool: &PgPool,
    provider: Provider,
    identity: &Identity,
) -> Result<UserId, AuthError> {
    let provider = match provider {
        Provider::Google => "google",
    };
    let known = sqlx::query_scalar!(
        "SELECT user_id FROM identities WHERE provider = $1 AND subject = $2",
        provider,
        identity.subject
    )
    .fetch_optional(pool)
    .await?;
    if let Some(user) = known {
        return Ok(UserId::from_uuid(user));
    }
    let user = sqlx::query_scalar!("SELECT id FROM users WHERE email = $1", identity.email)
        .fetch_optional(pool)
        .await?
        .ok_or(AuthError::NotInvited)?;
    // Either unique key may conflict: this account was linked concurrently (fine), or the user
    // already has another account at this provider (refused). The owner read settles both.
    sqlx::query!(
        "INSERT INTO identities (provider, subject, user_id) VALUES ($1, $2, $3) \
         ON CONFLICT DO NOTHING",
        provider,
        identity.subject,
        user
    )
    .execute(pool)
    .await?;
    let owner = sqlx::query_scalar!(
        "SELECT user_id FROM identities WHERE provider = $1 AND subject = $2",
        provider,
        identity.subject
    )
    .fetch_optional(pool)
    .await?
    .ok_or(AuthError::NotInvited)?;
    Ok(UserId::from_uuid(owner))
}

async fn create_session(pool: &PgPool, user: UserId, device: &str) -> Result<Tokens, AuthError> {
    let (access, refresh) = (new_token()?, new_token()?);
    sqlx::query!(
        "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, \
         refresh_expires_at, device_name) \
         VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5::int), \
         now() + make_interval(secs => $6::int), $7)",
        Uuid::now_v7(),
        user.as_uuid(),
        hash_token(&access),
        hash_token(&refresh),
        ACCESS_SECONDS,
        REFRESH_SECONDS,
        device
    )
    .execute(pool)
    .await?;
    Ok(tokens(user, access, refresh))
}

/// Swaps a refresh token for a new pair. A retired refresh token coming back means two parties
/// hold the session, so the session ends (ADR 0004).
pub(crate) async fn refresh(
    pool: &PgPool,
    hub: &Hub,
    refresh_token: &str,
) -> Result<Tokens, AuthError> {
    let presented = hash_token(refresh_token);
    let (access, refresh) = (new_token()?, new_token()?);
    let rotated = sqlx::query_scalar!(
        "UPDATE sessions SET access_hash = $2, refresh_hash = $3, \
         previous_refresh_hash = refresh_hash, \
         access_expires_at = now() + make_interval(secs => $4::int), \
         refresh_expires_at = least(now() + make_interval(secs => $5::int), \
                                    created_at + make_interval(days => $6::int)), \
         last_used_at = now() \
         WHERE refresh_hash = $1 AND revoked_at IS NULL AND refresh_expires_at > now() \
         AND created_at > now() - make_interval(days => $6::int) \
         RETURNING user_id",
        presented,
        hash_token(&access),
        hash_token(&refresh),
        ACCESS_SECONDS,
        REFRESH_SECONDS,
        SESSION_DAYS
    )
    .fetch_optional(pool)
    .await?;
    if let Some(user) = rotated {
        return Ok(tokens(UserId::from_uuid(user), access, refresh));
    }
    let reused = sqlx::query_scalar!(
        "UPDATE sessions SET revoked_at = now() \
         WHERE previous_refresh_hash = $1 AND revoked_at IS NULL RETURNING id",
        presented
    )
    .fetch_optional(pool)
    .await?;
    if let Some(session) = reused {
        tracing::warn!("retired refresh token presented; session revoked");
        hub.revoke(session);
    }
    Err(AuthError::Unauthorized)
}

/// The session and user behind a live access token.
pub(crate) async fn authenticate(
    pool: &PgPool,
    access_token: &str,
) -> Result<(Uuid, UserId), AuthError> {
    let session = sqlx::query!(
        "SELECT id, user_id FROM sessions \
         WHERE access_hash = $1 AND revoked_at IS NULL AND access_expires_at > now()",
        hash_token(access_token)
    )
    .fetch_optional(pool)
    .await?
    .ok_or(AuthError::Unauthorized)?;
    Ok((session.id, UserId::from_uuid(session.user_id)))
}

pub(crate) async fn sign_out(pool: &PgPool, hub: &Hub, session: Uuid) -> Result<(), AuthError> {
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL",
        session
    )
    .execute(pool)
    .await?;
    hub.revoke(session);
    Ok(())
}

/// Deletes sessions that expired or were revoked over a week ago; returns how many.
pub async fn purge_sessions(pool: &PgPool) -> Result<u64, DbError> {
    let purged = sqlx::query!(
        "DELETE FROM sessions \
         WHERE refresh_expires_at < now() - make_interval(days => $1::int) \
         OR revoked_at < now() - make_interval(days => $1::int)",
        PURGE_AFTER_DAYS
    )
    .execute(pool)
    .await
    .map_err(DbError::from)?;
    Ok(purged.rows_affected())
}

pub(crate) async fn me(pool: &PgPool, user: UserId) -> Result<Me, AuthError> {
    let row = sqlx::query!(
        "SELECT name, email FROM users WHERE id = $1",
        user.as_uuid()
    )
    .fetch_optional(pool)
    .await?
    .ok_or(AuthError::Unauthorized)?;
    let mut tx = pool.begin().await?;
    // RLS `self` policies: this user's own memberships and their workspaces, across tenants.
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(user.to_string())
        .execute(&mut *tx)
        .await?;
    let memberships = sqlx::query!(
        "SELECT w.id, w.name, w.slug, m.role FROM memberships m \
         JOIN workspaces w ON w.id = m.workspace_id \
         WHERE m.user_id = $1 AND m.status = 'active' ORDER BY w.name",
        user.as_uuid()
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let workspaces = memberships
        .into_iter()
        .map(|m| {
            Ok(MyWorkspace {
                id: WorkspaceId::from_uuid(m.id),
                name: m.name,
                slug: m.slug,
                role: db::workspace_role(&m.role)?,
            })
        })
        .collect::<Result<_, DbError>>()?;
    Ok(Me {
        user,
        name: row.name,
        email: row.email,
        workspaces,
    })
}

fn tokens(user: UserId, access_token: String, refresh_token: String) -> Tokens {
    Tokens {
        user,
        access_token,
        access_expires_in: ACCESS_SECONDS.unsigned_abs(),
        refresh_token,
    }
}

fn unix_now() -> u64 {
    // A clock before 1970 fails closed: every token reads as expired.
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests;
