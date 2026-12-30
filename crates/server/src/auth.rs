//! Sign-in (ADR 0004): code exchange with the provider, ID-token checks, account linking and
//! Loomis sessions. Only SHA-256 hashes of Loomis tokens are stored.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::{Closed, NAME_MAX, PictureId, UserId, WorkspaceId};
use protocol::{
    Change, ClosedWorkspace, MEANT, Me, MyWorkspace, Needs, Provider, Row, SessionRow,
    SignInRequest, StatementRequest, Tokens, meant_for,
};
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    audit::{self, By, Kind, Origin},
    db::{self, DbError},
    files::Signer,
    sync::Hub,
};
pub use google::AccountSheet;
pub(crate) use google::new_number;

mod google;
pub(crate) mod second;

const ACCESS_SECONDS: i32 = 15 * 60;
const REFRESH_SECONDS: i32 = 30 * 24 * 60 * 60;
/// How long a refresh token still works once swapped: the app may never have seen the reply.
const LOST_REPLY_SECONDS: i32 = 30;
/// Refreshing slides the 30 days, but a session never outlives this, counted from sign-in.
const SESSION_DAYS: i32 = 90;
/// Dead sessions stay this long, so a late reuse of a stolen token is still logged as one.
const PURGE_AFTER_DAYS: i32 = 7;
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_DEVICE_NAME: usize = 100;

/// An OIDC provider the server exchanges authorization codes with.
pub struct OidcProvider {
    pub kind: Provider,
    pub authorize_url: String,
    pub token_url: String,
    /// Google's accepted issuers; Microsoft's issuer is built from each token's tenant.
    pub issuers: Vec<String>,
    pub client_id: String,
    /// Empty for a public client, which proves the code with PKCE alone.
    pub client_secret: String,
    /// Microsoft only: `common`, `organizations`, `consumers` or one tenant id.
    pub tenant: String,
    /// The redirect the provider registered, when it matches it exactly (GitHub). The client
    /// listens on its port and sends it back unchanged.
    pub redirect: Option<String>,
    /// GitHub only: where its user and email APIs are.
    pub user_api: String,
    pub emails_api: String,
    /// Google only: its account sheet in our Android app.
    pub sheet: Option<AccountSheet>,
    /// Where apps reach this server, as in `https://loomis.example.com`. A sign-in that was meant
    /// for another server is refused; None cannot tell.
    pub origin: Option<String>,
}

/// Microsoft's tenant of personal accounts; they own their email, work accounts must prove it.
const CONSUMER_TENANT: &str = "9188040d-6c67-4c5b-b112-36a304b66dad";

impl OidcProvider {
    /// `tenant` must be `common`, `organizations`, `consumers` or a tenant id (see
    /// `valid_tenant`).
    pub fn microsoft(client_id: String, client_secret: Option<String>, tenant: &str) -> Self {
        let base = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0");
        Self {
            kind: Provider::Microsoft,
            authorize_url: format!("{base}/authorize"),
            token_url: format!("{base}/token"),
            issuers: Vec::new(),
            client_id,
            client_secret: client_secret.unwrap_or_default(),
            tenant: tenant.to_lowercase(),
            redirect: None,
            user_api: String::new(),
            emails_api: String::new(),
            sheet: None,
            origin: None,
        }
    }

    /// The tenant forms Microsoft's endpoints take that this server can match against a token's
    /// `tid`: the three audiences, or a tenant id.
    pub(crate) fn valid_tenant(tenant: &str) -> bool {
        matches!(tenant, "common" | "organizations" | "consumers")
            || Uuid::parse_str(tenant).is_ok()
    }

    /// Checks that an app made `secret`, see [`meant_for`], to sign in to this server.
    fn check_meant(&self, secret: &str, seed: &str, number: &str) -> Result<(), AuthError> {
        let Some(origin) = &self.origin else {
            return Ok(());
        };
        let meant = Sha256::digest(meant_for(seed, origin, number));
        if secret.strip_prefix(MEANT) == Some(&URL_SAFE_NO_PAD.encode(meant)) {
            return Ok(());
        }
        tracing::warn!(%origin, "a sign-in meant for another address than LOOMIS_PUBLIC_URL");
        Err(AuthError::OtherAddress)
    }

    /// Whether a token from tenant `tid` may sign in here.
    fn admits_tenant(&self, tid: &str) -> bool {
        let tid = tid.to_lowercase();
        match self.tenant.as_str() {
            "common" => true,
            "organizations" => tid != CONSUMER_TENANT,
            "consumers" => tid == CONSUMER_TENANT,
            one => tid == one,
        }
    }

    pub fn google(client_id: String, client_secret: String) -> Self {
        Self {
            kind: Provider::Google,
            tenant: String::new(),
            authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            issuers: vec![
                "https://accounts.google.com".into(),
                "accounts.google.com".into(),
            ],
            client_id,
            client_secret,
            redirect: None,
            user_api: String::new(),
            emails_api: String::new(),
            sheet: None,
            origin: None,
        }
    }

    /// GitHub signs in with OAuth 2.0 and its user API, not OIDC: no id token, no issuers.
    pub fn github(
        client_id: String,
        client_secret: Option<String>,
        redirect: Option<String>,
    ) -> Self {
        Self {
            kind: Provider::GitHub,
            tenant: String::new(),
            authorize_url: "https://github.com/login/oauth/authorize".into(),
            token_url: "https://github.com/login/oauth/access_token".into(),
            issuers: Vec::new(),
            client_id,
            client_secret: client_secret.unwrap_or_default(),
            redirect,
            user_api: "https://api.github.com/user".into(),
            emails_api: "https://api.github.com/user/emails".into(),
            sheet: None,
            origin: None,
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
            kind: Provider::Google,
            tenant: String::new(),
            authorize_url: format!("{base}/authorize"),
            token_url: format!("{base}/token"),
            issuers: vec![base.to_owned()],
            client_id: "loomis-dev".into(),
            client_secret: "loomis-dev".into(),
            redirect: None,
            user_api: String::new(),
            emails_api: String::new(),
            sheet: None,
            origin: None,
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
    #[error("the sign-in is meant for another address")]
    OtherAddress,
    #[error("no invited account for this email")]
    NotInvited,
    #[error("open the link in the invitation mail first, to confirm that the address is yours")]
    Unproven,
    #[error("we sent a mail to that address: open its link, then sign in again")]
    Mailed,
    #[error("that code is not right")]
    WrongCode,
    #[error("too many wrong codes: wait a quarter of an hour")]
    TooManyCodes,
    #[error("not a member of this workspace")]
    NotMember,
    #[error("this sign-in does not open the workspace")]
    Closed(Needs),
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
    /// Display name, when the provider gives a usable one.
    pub(crate) name: Option<String>,
    /// Whether the provider itself runs the mailbox. All of them also let in addresses of others,
    /// whose mailbox was confirmed once, however long ago.
    pub(crate) runs_mail: bool,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    azp: Option<String>,
    exp: u64,
    nonce: String,
    sub: String,
    /// Google: the company whose accounts it runs.
    hd: Option<String>,
    #[serde(default)]
    email: Option<String>,
    /// Google.
    #[serde(default)]
    email_verified: Option<bool>,
    /// Microsoft: the tenant, and whether that tenant proved it owns the email's domain.
    #[serde(default)]
    tid: Option<String>,
    #[serde(default)]
    xms_edov: Option<bool>,
    #[serde(default)]
    name: Option<String>,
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
/// The signature is not checked: TLS to the provider authenticates it, and the code is bound to
/// this client by its secret or PKCE verifier (OIDC Core 3.1.3.7 step 6).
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
    let claims = claims(payload)?;
    let email_owned = match provider.kind {
        Provider::Google => {
            if !provider.issuers.contains(&claims.iss) {
                return Err(InvalidIdToken("issuer"));
            }
            claims.email_verified == Some(true)
        }
        Provider::Microsoft => {
            let tid = claims.tid.as_deref().ok_or(InvalidIdToken("tenant"))?;
            if claims.iss != format!("https://login.microsoftonline.com/{tid}/v2.0") {
                return Err(InvalidIdToken("issuer"));
            }
            if !provider.admits_tenant(tid) {
                return Err(InvalidIdToken("tenant"));
            }
            // Work accounts: an admin can set any email, so only a verified domain counts.
            tid.eq_ignore_ascii_case(CONSUMER_TENANT) || claims.xms_edov == Some(true)
        }
        // GitHub signs in with its user API, never an id token.
        Provider::GitHub => return Err(InvalidIdToken("github has no id token")),
    };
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
    if claims.nonce != nonce {
        return Err(InvalidIdToken("nonce"));
    }
    identity(claims, email_owned, now)
}

fn claims(payload: &str) -> Result<Claims, AuthError> {
    let payload = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| AuthError::InvalidIdToken("encoding"))?;
    serde_json::from_slice(&payload).map_err(|_| AuthError::InvalidIdToken("claims"))
}

/// The account in an ID token that is for this server, if it is still good and the provider says
/// that the email is its own.
fn identity(claims: Claims, email_owned: bool, now: u64) -> Result<Identity, AuthError> {
    use AuthError::InvalidIdToken;
    if claims.exp <= now {
        return Err(InvalidIdToken("expired"));
    }
    if !email_owned {
        return Err(InvalidIdToken("email not verified"));
    }
    if claims.sub.is_empty() || claims.sub.len() > 255 {
        return Err(InvalidIdToken("subject"));
    }
    let email = claims.email.ok_or(InvalidIdToken("email"))?;
    let name = claims
        .name
        .map(|name| name.trim().chars().take(NAME_MAX).collect::<String>())
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control));
    let email = email.to_lowercase();
    let ends = |mails: &[&str]| mails.iter().any(|mail| email.ends_with(mail));
    let runs_mail = if claims.iss.ends_with("accounts.google.com") {
        ends(&["@gmail.com"]) || claims.hd.is_some_and(|company| !company.is_empty())
    } else {
        // A company proved its own domain, or the sign-in was refused before this.
        !claims.iss.contains(CONSUMER_TENANT)
            || ends(&["@outlook.com", "@hotmail.com", "@live.com", "@msn.com"])
    };
    Ok(Identity {
        subject: claims.sub,
        email,
        name,
        runs_mail,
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

/// What a REST request was made with: a sign-in, or an API token of one workspace.
pub(crate) enum Bearer {
    Session(Uuid),
    ApiToken(Uuid),
}

/// The bearer credential of a REST request and its user: a session access token, or an API token
/// (looked up by its hash, which is all the server keeps).
pub(crate) async fn api_user(pool: &PgPool, token: &str) -> Result<(Bearer, UserId), AuthError> {
    if let Ok((session, user)) = authenticate(pool, token, None).await {
        return Ok((Bearer::Session(session), user));
    }
    let hash = hash_token(token);
    let found = sqlx::query!(
        "SELECT id, workspace_id, user_id FROM api_tokens \
         WHERE token_hash = $1 AND revoked_at IS NULL \
         AND (expires_at IS NULL OR expires_at > now())",
        &hash
    )
    .fetch_optional(pool)
    .await?;
    let Some(found) = found else {
        return Err(AuthError::Unauthorized);
    };
    // The last use is bookkeeping; it never refuses the request.
    if let Err(error) = sqlx::query!(
        "UPDATE api_tokens SET last_used_at = now() WHERE id = $1",
        found.id
    )
    .execute(pool)
    .await
    {
        tracing::warn!(%error, "api token last use not recorded");
    }
    Ok((
        Bearer::ApiToken(found.workspace_id),
        UserId::from_uuid(found.user_id),
    ))
}

pub(crate) fn http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(PROVIDER_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
}

pub(crate) async fn sign_in(
    pool: &PgPool,
    hub: &Hub,
    http: &reqwest::Client,
    provider: &OidcProvider,
    request: SignInRequest,
    from: &Origin,
) -> Result<Tokens, AuthError> {
    let redirect_uri = check_redirect(&request.redirect_uri)?;
    // RFC 7636 4.1: 43..=128 unreserved characters.
    let verifier = &request.code_verifier;
    let unreserved = |c: u8| c.is_ascii_alphanumeric() || b"-._~".contains(&c);
    if !(43..=128).contains(&verifier.len()) || !verifier.bytes().all(unreserved) {
        return Err(AuthError::BadRequest("code_verifier"));
    }
    if verifier.starts_with(MEANT) {
        let seed = request.seed.as_deref();
        let seed = seed.ok_or(AuthError::BadRequest("seed"))?;
        provider.check_meant(verifier, seed, "")?;
    }
    check_device(&request.device_name)?;
    let identity = if provider.kind == Provider::GitHub {
        github_identity(
            http,
            provider,
            &request.code,
            verifier,
            redirect_uri.as_str(),
        )
        .await?
    } else {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", &request.code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri.as_str()),
            ("client_id", &provider.client_id),
        ];
        if !provider.client_secret.is_empty() {
            form.push(("client_secret", &provider.client_secret));
        }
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
        verify_id_token(&body.id_token, provider, &request.nonce, unix_now())?
    };
    admit(
        pool,
        hub,
        provider.kind,
        &identity,
        &request.device_name,
        from,
    )
    .await
}

/// Signs in with the statement Google's account sheet gave the phone.
pub(crate) async fn sign_in_with_statement(
    pool: &PgPool,
    hub: &Hub,
    http: &reqwest::Client,
    signer: &Signer,
    google: &OidcProvider,
    request: &StatementRequest,
    from: &Origin,
) -> Result<Tokens, AuthError> {
    check_device(&request.device_name)?;
    let identity = google.stated(http, signer, request).await?;
    admit(
        pool,
        hub,
        Provider::Google,
        &identity,
        &request.device_name,
        from,
    )
    .await
}

fn check_device(name: &str) -> Result<(), AuthError> {
    if name.chars().count() > MAX_DEVICE_NAME || name.chars().any(char::is_control) {
        return Err(AuthError::BadRequest("device_name"));
    }
    Ok(())
}

/// Lets in whoever the provider says this is, if a workspace has or invites them.
async fn admit(
    pool: &PgPool,
    hub: &Hub,
    provider: Provider,
    identity: &Identity,
    device: &str,
    from: &Origin,
) -> Result<Tokens, AuthError> {
    let user = link_user(pool, hub, provider, identity).await?;
    // Anyone can invite any address: someone who is in a workspace already answers each new
    // invitation on the page its mail links to. An account that does not prove the address joins
    // only after that page.
    let joins = workspaces_of(pool, user).await?.is_empty();
    if joins
        && !identity.runs_mail
        && !crate::invite::waiting(pool, &identity.email)
            .await?
            .is_empty()
        && !crate::invite::proven(pool, &identity.email).await?
    {
        return Err(AuthError::Unproven);
    }
    let (session, tokens) = create_session(pool, user, provider, device, from).await?;
    let by = By {
        user,
        session: Some(session),
    };
    if joins {
        crate::invite::accept(pool, hub, by, &identity.email).await?;
    }
    let what = format!("Signed in with {}", provider.name());
    note_everywhere(pool, by, Kind::SignIn, &what).await?;
    Ok(tokens)
}

#[derive(Deserialize)]
struct GithubToken {
    access_token: Option<String>,
}

#[derive(Deserialize)]
struct GithubUser {
    id: u64,
    login: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct GithubEmail {
    email: String,
    primary: bool,
    verified: bool,
}

/// GitHub's account, from the OAuth code: its token API, then its user API, whose email must be
/// verified. GitHub has no OIDC id token, so nothing is decoded here; PKCE and the client secret
/// prove the exchange.
async fn github_identity(
    http: &reqwest::Client,
    provider: &OidcProvider,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<Identity, AuthError> {
    let response = http
        .post(&provider.token_url)
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&[
            ("client_id", provider.client_id.as_str()),
            ("client_secret", provider.client_secret.as_str()),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri),
        ])
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(error = %error.without_url(), "github token request failed");
            AuthError::Provider
        })?;
    if !response.status().is_success() {
        tracing::warn!(status = %response.status(), "github did not accept the code");
        return Err(AuthError::CodeRejected);
    }
    let token: GithubToken = response.json().await.map_err(|_| AuthError::Provider)?;
    let token = token.access_token.ok_or(AuthError::Provider)?;
    let get = |url: &str| {
        http.get(url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .header(reqwest::header::USER_AGENT, "loomis")
            .bearer_auth(&token)
            .send()
    };
    let user: GithubUser = get(&provider.user_api)
        .await
        .map_err(|_| AuthError::Provider)?
        .json()
        .await
        .map_err(|_| AuthError::Provider)?;
    // Only the emails list says which are proved, not the profile.
    let emails: Vec<GithubEmail> = get(&provider.emails_api)
        .await
        .map_err(|_| AuthError::Provider)?
        .json()
        .await
        .map_err(|_| AuthError::Provider)?;
    let email = emails
        .into_iter()
        .find(|email| email.primary && email.verified)
        .map(|email| email.email)
        .ok_or(AuthError::NotInvited)?;
    Ok(Identity {
        subject: user.id.to_string(),
        email: email.to_lowercase(),
        name: user.name.or(Some(user.login)),
        // GitHub asked once whether the address is theirs, however long ago.
        runs_mail: false,
    })
}

/// A known provider account signs straight in; otherwise its verified email must belong to an
/// invited user without an account at this provider yet, and the account is linked to them.
async fn link_user(
    pool: &PgPool,
    hub: &Hub,
    provider: Provider,
    identity: &Identity,
) -> Result<UserId, AuthError> {
    let method = provider;
    let provider = db::provider_sql(method);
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
        .await?;
    let user = match user {
        Some(user) => user,
        None if crate::invite::waiting(pool, &identity.email)
            .await?
            .is_empty() =>
        {
            return Err(AuthError::NotInvited);
        }
        None => new_user(pool, &identity.email).await?,
    };
    // Linking and the invitee's own name land together; `invited` follows from identities.
    let mut tx = pool.begin().await?;
    let first = sqlx::query_scalar!(
        r#"SELECT NOT EXISTS (SELECT 1 FROM identities WHERE user_id = $1) AS "first!""#,
        user
    )
    .fetch_one(&mut *tx)
    .await?;
    // Whoever had an address before must not get into the account of who has it now, nor into a
    // workspace that invites who has it now.
    if !identity.runs_mail {
        // The owner a server was set up with has no invitation, and was named by who runs it.
        let nowhere = workspaces_of(pool, UserId::from_uuid(user))
            .await?
            .is_empty();
        if nowhere && !crate::invite::proven(pool, &identity.email).await? {
            return Err(AuthError::Unproven);
        }
        if !first && !nowhere {
            second::ask(pool, UserId::from_uuid(user), method, identity).await?;
            return Err(AuthError::Mailed);
        }
    }
    // Either unique key may conflict: this account was linked concurrently (fine), or the user
    // already has another account at this provider (refused). The owner read settles both.
    sqlx::query!(
        "INSERT INTO identities (provider, subject, user_id) VALUES ($1, $2, $3) \
         ON CONFLICT DO NOTHING",
        provider,
        identity.subject,
        user
    )
    .execute(&mut *tx)
    .await?;
    let owner = sqlx::query_scalar!(
        "SELECT user_id FROM identities WHERE provider = $1 AND subject = $2",
        provider,
        identity.subject
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AuthError::NotInvited)?;
    let joined = first && owner == user;
    if let (true, Some(name)) = (joined, identity.name.as_deref()) {
        sqlx::query!("UPDATE users SET name = $2 WHERE id = $1", user, name)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if joined {
        // They are no longer invited, and go by their own name.
        announce(pool, hub, UserId::from_uuid(user), None).await;
    }
    Ok(UserId::from_uuid(owner))
}

/// The account of an invited person signing in for the first time.
async fn new_user(pool: &PgPool, email: &str) -> Result<Uuid, AuthError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO users (id, email, name) VALUES ($1, $2, $3) \
         ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email RETURNING id",
        Uuid::now_v7(),
        email,
        domain::invitee_name("", email)
    )
    .fetch_one(pool)
    .await?)
}

/// Streams `user`'s member row as it is now to every workspace they belong to, save `except`. What
/// changed is stored already: whoever misses it sees it at their next snapshot.
pub(crate) async fn announce(pool: &PgPool, hub: &Hub, user: UserId, except: Option<WorkspaceId>) {
    if let Err(error) = try_announce(pool, hub, user, except).await {
        tracing::warn!(%error, "member row not published");
    }
}

async fn try_announce(
    pool: &PgPool,
    hub: &Hub,
    user: UserId,
    except: Option<WorkspaceId>,
) -> Result<(), AuthError> {
    let mut workspaces = workspaces_of(pool, user).await?;
    workspaces.retain(|workspace| Some(*workspace) != except);
    for workspace in workspaces {
        let writer = hub.writer(workspace).await;
        let mut tx = db::begin_write(pool, workspace).await?;
        let Some(row) = db::member_row(&mut tx, user).await? else {
            continue;
        };
        let row = Row::Member(row);
        let sync_id = db::log_change(
            &mut tx,
            workspace,
            None,
            Some(user),
            &row,
            user.as_uuid(),
            "update",
        )
        .await?;
        tx.commit().await?;
        writer.publish(vec![Change { sync_id, row }]);
    }
    Ok(())
}

/// The workspaces `user` is an active member of.
pub(crate) async fn workspaces_of(
    pool: &PgPool,
    user: UserId,
) -> Result<Vec<WorkspaceId>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // RLS `self` policy: this user's own memberships, across workspaces.
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(user.to_string())
        .execute(&mut *tx)
        .await?;
    let found = sqlx::query_scalar!(
        "SELECT workspace_id FROM memberships WHERE user_id = $1 AND status = 'active'",
        user.as_uuid()
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(found.into_iter().map(WorkspaceId::from_uuid).collect())
}

async fn create_session(
    pool: &PgPool,
    user: UserId,
    provider: Provider,
    device: &str,
    from: &Origin,
) -> Result<(Uuid, Tokens), AuthError> {
    let id = Uuid::now_v7();
    let (access, refresh) = (new_token()?, new_token()?);
    sqlx::query!(
        "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, \
         refresh_expires_at, device_name, provider, ip, app) \
         VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5::int), \
         now() + make_interval(secs => $6::int), $7, $8, \
         $9::text::inet, $10)",
        id,
        user.as_uuid(),
        hash_token(&access),
        hash_token(&refresh),
        ACCESS_SECONDS,
        REFRESH_SECONDS,
        device,
        db::provider_sql(provider),
        from.address(),
        from.app
    )
    .execute(pool)
    .await?;
    Ok((id, tokens(user, access, refresh)))
}

/// Swaps a refresh token for a new pair, twice if the first reply was lost
/// (`LOST_REPLY_SECONDS`). The pair being replaced is the retired one from then on. A retired
/// refresh token coming back later means two parties hold the session, so the session ends
/// (ADR 0004), and so does one left unused for longer than a workspace of its person allows.
pub(crate) async fn refresh(
    pool: &PgPool,
    hub: &Hub,
    refresh_token: &str,
) -> Result<Tokens, AuthError> {
    let presented = hash_token(refresh_token);
    end_idle(pool, hub, &presented).await?;
    let (access, refresh) = (new_token()?, new_token()?);
    let rotated = sqlx::query_scalar!(
        "WITH rotated AS ( \
         UPDATE sessions SET access_hash = $2, refresh_hash = $3, \
         previous_refresh_hash = refresh_hash, \
         access_expires_at = now() + make_interval(secs => $4::int), \
         refresh_expires_at = least(now() + make_interval(secs => $5::int), \
                                    created_at + make_interval(days => $6::int)), \
         last_used_at = now() \
         WHERE (refresh_hash = $1 OR (previous_refresh_hash = $1 \
                AND last_used_at > now() - make_interval(secs => $7::int))) \
         AND revoked_at IS NULL AND refresh_expires_at > now() \
         AND created_at > now() - make_interval(days => $6::int) \
         RETURNING id, user_id, previous_refresh_hash), \
         retired AS ( \
         INSERT INTO retired_refresh_tokens (refresh_hash, session_id) \
         SELECT previous_refresh_hash, id FROM rotated) \
         SELECT user_id FROM rotated",
        presented,
        hash_token(&access),
        hash_token(&refresh),
        ACCESS_SECONDS,
        REFRESH_SECONDS,
        SESSION_DAYS,
        LOST_REPLY_SECONDS
    )
    .fetch_optional(pool)
    .await?;
    if let Some(user) = rotated {
        return Ok(tokens(UserId::from_uuid(user), access, refresh));
    }
    let reused = sqlx::query!(
        "UPDATE sessions SET revoked_at = now() \
         WHERE revoked_at IS NULL AND (previous_refresh_hash = $1 OR id = ( \
         SELECT session_id FROM retired_refresh_tokens WHERE refresh_hash = $1 \
         AND retired_at <= now() - make_interval(secs => $2::int))) \
         RETURNING id, user_id",
        presented,
        LOST_REPLY_SECONDS
    )
    .fetch_optional(pool)
    .await?;
    if let Some(reused) = reused {
        tracing::warn!("retired refresh token presented; session revoked");
        hub.revoke(reused.id);
        // Whoever else had the sign-in may have made these with it.
        sqlx::query!(
            "UPDATE api_tokens SET revoked_at = now() WHERE session_id = $1 AND revoked_at IS NULL",
            reused.id
        )
        .execute(pool)
        .await?;
        let by = By {
            user: UserId::from_uuid(reused.user_id),
            session: Some(reused.id),
        };
        let what = "Signed out: a sign-in key that was already replaced was used again";
        note_everywhere(pool, by, Kind::Security, what).await?;
    }
    Err(AuthError::Unauthorized)
}

/// Ends the session with this refresh token if it went unused for more days than the strictest
/// workspace its person is in allows.
async fn end_idle(pool: &PgPool, hub: &Hub, refresh_hash: &[u8]) -> Result<(), AuthError> {
    let mut tx = pool.begin().await?;
    // RLS `self` policies: this person's own memberships and their workspaces.
    sqlx::query(
        "SELECT set_config('app.user_id', user_id::text, true) FROM sessions \
         WHERE refresh_hash = $1",
    )
    .bind(refresh_hash)
    .execute(&mut *tx)
    .await?;
    let ended = sqlx::query_scalar!(
        "UPDATE sessions s SET revoked_at = now() \
         WHERE refresh_hash = $1 AND revoked_at IS NULL \
         AND last_used_at < now() - make_interval(days => ( \
             SELECT min(w.idle_days)::int FROM memberships m \
             JOIN workspaces w ON w.id = m.workspace_id \
             WHERE m.user_id = s.user_id AND m.status = 'active')) RETURNING id",
        refresh_hash
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    if let Some(session) = ended {
        hub.revoke(session);
    }
    Ok(())
}

/// The session and user behind a live access token.
pub(crate) async fn authenticate(
    pool: &PgPool,
    access_token: &str,
    from: Option<&Origin>,
) -> Result<(Uuid, UserId), AuthError> {
    let address = from.and_then(Origin::address);
    let app = from.map(|from| from.app.as_str());
    let session = sqlx::query!(
        r#"SELECT id, user_id,
                  host(ip) IS DISTINCT FROM $2 OR app IS DISTINCT FROM $3 AS "moved!"
           FROM sessions
           WHERE access_hash = $1 AND revoked_at IS NULL AND access_expires_at > now()"#,
        hash_token(access_token),
        address,
        app
    )
    .fetch_optional(pool)
    .await?
    .ok_or(AuthError::Unauthorized)?;
    // Where it is used from is bookkeeping for the audit log; it never refuses the request.
    if session.moved
        && from.is_some()
        && let Err(error) = sqlx::query!(
            "UPDATE sessions SET ip = $2::text::inet, app = $3 WHERE id = $1",
            session.id,
            address,
            app
        )
        .execute(pool)
        .await
    {
        tracing::warn!(%error, "where a session is used from was not recorded");
    }
    Ok((session.id, UserId::from_uuid(session.user_id)))
}

pub(crate) async fn sign_out(
    pool: &PgPool,
    hub: &Hub,
    by: By,
    session: Uuid,
) -> Result<(), AuthError> {
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL",
        session
    )
    .execute(pool)
    .await?;
    hub.revoke(session);
    note_everywhere(pool, by, Kind::SignIn, "Signed out").await
}

/// `user`'s live sign-ins, the last used first; `current` is the one asking.
pub(crate) async fn sessions(
    pool: &PgPool,
    user: UserId,
    current: Uuid,
) -> Result<Vec<SessionRow>, DbError> {
    Ok(sqlx::query_as!(
        SessionRow,
        r#"SELECT id, COALESCE(device_name, '') AS "device!", id = $2 AS "current!",
                  (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                  (extract(epoch FROM last_used_at) * 1000)::bigint AS "last_used_ms!"
           FROM sessions
           WHERE user_id = $1 AND revoked_at IS NULL AND refresh_expires_at > now()
           ORDER BY last_used_at DESC, id DESC"#,
        user.as_uuid(),
        current
    )
    .fetch_all(pool)
    .await?)
}

/// Ends `session`, one of the caller's own; false when it is not, or has ended already.
pub(crate) async fn end_session(
    pool: &PgPool,
    hub: &Hub,
    by: By,
    session: Uuid,
) -> Result<bool, AuthError> {
    let ended = sqlx::query_scalar!(
        "UPDATE sessions SET revoked_at = now() WHERE id = $1 AND user_id = $2 \
         AND revoked_at IS NULL AND refresh_expires_at > now() RETURNING device_name",
        session,
        by.user.as_uuid()
    )
    .fetch_optional(pool)
    .await?;
    let Some(device) = ended else {
        return Ok(false);
    };
    hub.revoke(session);
    let device = (device.filter(|name| !name.is_empty())).unwrap_or("an unnamed device".into());
    note_everywhere(pool, by, Kind::Security, &format!("Signed out of {device}")).await?;
    Ok(true)
}

/// Adds an entry to the audit log of every workspace its person is in.
pub(crate) async fn note_everywhere(
    pool: &PgPool,
    by: By,
    kind: Kind,
    what: &str,
) -> Result<(), AuthError> {
    for workspace in workspaces_of(pool, by.user).await? {
        let mut tx = db::begin_write(pool, workspace).await?;
        audit::record(&mut tx, workspace, by, kind, what).await?;
        tx.commit().await?;
    }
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

pub(crate) async fn me(pool: &PgPool, user: UserId, session: Uuid) -> Result<Me, AuthError> {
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
        "SELECT w.id, w.name, w.slug, w.picture_id, w.look, m.role FROM memberships m \
         JOIN workspaces w ON w.id = m.workspace_id \
         WHERE m.user_id = $1 AND m.status = 'active' ORDER BY w.name",
        user.as_uuid()
    )
    .fetch_all(&mut *tx)
    .await?;
    let closed = sqlx::query!(
        r#"SELECT w.id, w.name, coalesce(b.reason, m.suspended_reason) AS "reason!",
               b.user_id IS NOT NULL AS "banned!",
               (extract(epoch FROM b.until) * 1000)::bigint AS until_ms
           FROM memberships m JOIN workspaces w ON w.id = m.workspace_id
           LEFT JOIN workspace_bans b ON b.workspace_id = m.workspace_id AND b.user_id = m.user_id
           WHERE m.user_id = $1 AND m.status = 'archived' ORDER BY w.name"#,
        user.as_uuid()
    )
    .fetch_all(&mut *tx)
    .await?;
    let entries = db::entries(&mut tx, &[session]).await?;
    tx.commit().await?;
    let closed = closed.into_iter().map(|closed| ClosedWorkspace {
        id: WorkspaceId::from_uuid(closed.id),
        name: closed.name,
        banned: closed.banned,
        until_ms: closed.until_ms,
        reason: closed.reason,
    });
    let workspaces = memberships
        .into_iter()
        .map(|m| {
            Ok(MyWorkspace {
                id: WorkspaceId::from_uuid(m.id),
                name: m.name,
                slug: m.slug,
                role: db::workspace_role(&m.role)?,
                picture: m.picture_id.map(PictureId::from_uuid),
                look: m.look.map(db::look).transpose()?,
                needs: (entries.iter())
                    .find(|entry| entry.workspace == m.id)
                    .and_then(|entry| entry.closed)
                    .map(needs),
            })
        })
        .collect::<Result<_, DbError>>()?;
    Ok(Me {
        user,
        name: row.name,
        email: row.email,
        workspaces,
        closed: closed.collect(),
    })
}

pub(crate) const fn needs(closed: Closed) -> Needs {
    match closed {
        Closed::Address => Needs::OtherAddress,
        Closed::Method => Needs::OtherMethod,
        Closed::SignIn => Needs::SignInAgain,
        Closed::SecondStep => Needs::SecondStep,
    }
}

fn tokens(user: UserId, access_token: String, refresh_token: String) -> Tokens {
    Tokens {
        user,
        access_token,
        access_expires_in: ACCESS_SECONDS.unsigned_abs(),
        refresh_token,
    }
}

pub(crate) fn unix_now() -> u64 {
    // A clock before 1970 fails closed: every token reads as expired.
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests;
