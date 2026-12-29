//! GitHub from the desktop app: sign in with GitHub's device flow (no client secret on the
//! device), list the repos the person can reach, and add Loomis's webhook to one. The token
//! stays on this device; the Loomis server never sees it.
mod work;

use std::time::Duration;

use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::json;

pub use work::GitHubPull;

/// What Loomis asks GitHub for: private repos, and adding webhooks to them.
const SCOPES: &str = "repo admin:repo_hook";
/// The webhook events Loomis reads.
const EVENTS: [&str; 6] = [
    "check_run",
    "create",
    "delete",
    "pull_request",
    "push",
    "status",
];
/// At most this many pages of 100 repos.
const PAGES: u32 = 10;
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum GitHubError {
    #[error("cannot reach GitHub: {0}")]
    Http(#[from] reqwest::Error),
    #[error("GitHub is having trouble (it answered {0}). Try again in a minute.")]
    Status(u16),
    /// The token was revoked or expired: only signing in again helps.
    #[error("GitHub no longer accepts this sign-in. Connect GitHub again.")]
    SignedOut,
    #[error("{0}")]
    Refused(String),
}

/// A sign-in waiting for the person to enter `user_code` at `verification_uri`.
#[derive(Debug, Clone, Deserialize)]
pub struct Device {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    /// Seconds to wait between checks.
    pub interval: u64,
    /// Seconds the code lasts.
    pub expires_in: u64,
}

/// Where a device sign-in stands.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    /// Not approved yet: check again after the interval.
    Pending,
    /// Checking too often: wait this many seconds between checks from now on.
    SlowDown(u64),
    Token(String),
    /// Refused, expired or turned off: the message says which.
    Failed(String),
}

/// One repo the person can reach on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GitHubRepo {
    pub full_name: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    permissions: Option<Permissions>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Permissions {
    #[serde(default)]
    admin: bool,
}

impl GitHubRepo {
    /// Whether GitHub lets the person add a webhook here; true when it did not say.
    pub fn admin(&self) -> bool {
        self.permissions.as_ref().is_none_or(|may| may.admin)
    }
}

/// A webhook as GitHub lists it.
#[derive(Deserialize)]
struct Hook {
    id: u64,
    #[serde(default)]
    events: Vec<String>,
    config: HookConfig,
}

#[derive(Deserialize)]
struct HookConfig {
    #[serde(default)]
    url: String,
}

/// Whether `url` names this machine, which GitHub cannot post to.
pub fn local_address(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or(rest);
    let host = host
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(host, |(name, _)| name);
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|name| host.eq_ignore_ascii_case(name))
}

/// GitHub's sign-in and REST API.
pub struct GitHub {
    http: reqwest::Client,
    login: Url,
    api: Url,
}

impl GitHub {
    pub fn new() -> Result<Self, GitHubError> {
        Self::with_bases("https://github.com/", "https://api.github.com/")
    }

    /// GitHub at other addresses, for a stand-in in tests.
    pub fn with_bases(login: &str, api: &str) -> Result<Self, GitHubError> {
        let bad = |_| GitHubError::Refused("bad GitHub address".to_owned());
        let http = crate::http::builder()
            .timeout(TIMEOUT)
            .user_agent("Loomis")
            .build()?;
        Ok(Self {
            http,
            login: Url::parse(login).map_err(bad)?,
            api: Url::parse(api).map_err(bad)?,
        })
    }

    fn at(base: &Url, path: &str) -> Result<Url, GitHubError> {
        base.join(path)
            .map_err(|_| GitHubError::Refused("bad GitHub address".to_owned()))
    }

    /// Starts a device sign-in for the OAuth app `client_id`.
    pub async fn start(&self, client_id: &str) -> Result<Device, GitHubError> {
        let response = self
            .http
            .post(Self::at(&self.login, "login/device/code")?)
            .header("Accept", "application/json")
            .form(&[("client_id", client_id), ("scope", SCOPES)])
            .send()
            .await?;
        let body = login_answer(response).await?;
        if let Some(error) = body.get("error").and_then(serde_json::Value::as_str) {
            return Err(GitHubError::Refused(device_message(error)));
        }
        serde_json::from_value(body)
            .map_err(|_| GitHubError::Refused("GitHub sent an unexpected answer".to_owned()))
    }

    /// Checks once whether the person approved `device`.
    pub async fn poll(&self, client_id: &str, device: &Device) -> Result<Poll, GitHubError> {
        let response = self
            .http
            .post(Self::at(&self.login, "login/oauth/access_token")?)
            .header("Accept", "application/json")
            .form(&[
                ("client_id", client_id),
                ("device_code", device.device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await?;
        let body = login_answer(response).await?;
        if let Some(token) = body.get("access_token").and_then(serde_json::Value::as_str) {
            return Ok(Poll::Token(token.to_owned()));
        }
        Ok(
            match body.get("error").and_then(serde_json::Value::as_str) {
                Some("authorization_pending") => Poll::Pending,
                Some("slow_down") => Poll::SlowDown(
                    body.get("interval")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(device.interval + 5),
                ),
                Some(error) => Poll::Failed(device_message(error)),
                None => Poll::Failed("GitHub sent an unexpected answer".to_owned()),
            },
        )
    }

    /// Checks at GitHub's pace until the person approves, refuses or the code expires. A check
    /// that did not get through is only a missed check.
    pub async fn wait(&self, client_id: &str, device: &Device) -> Result<String, GitHubError> {
        let mut interval = device.interval.max(1);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(device.expires_in);
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            match self.poll(client_id, device).await {
                Ok(Poll::Pending) | Err(GitHubError::Http(_) | GitHubError::Status(_)) => {}
                Ok(Poll::SlowDown(next)) => interval = next.max(interval),
                Ok(Poll::Token(token)) => return Ok(token),
                Ok(Poll::Failed(said)) => return Err(GitHubError::Refused(said)),
                Err(error) => return Err(error),
            }
        }
        Err(GitHubError::Refused(device_message("expired_token")))
    }

    /// Every repo the token reaches (own, collaborator, organisation), recently pushed first.
    pub async fn repos(&self, token: &str) -> Result<Vec<GitHubRepo>, GitHubError> {
        let mut all = Vec::new();
        for page in 1..=PAGES {
            let mut url = Self::at(&self.api, "user/repos")?;
            url.query_pairs_mut()
                .append_pair("per_page", "100")
                .append_pair("sort", "pushed")
                .append_pair("page", &page.to_string());
            let response = self
                .http
                .get(url)
                .bearer_auth(token)
                .header("Accept", "application/vnd.github+json")
                .send()
                .await?;
            let repos: Vec<GitHubRepo> = ok(response).await?.json().await?;
            let last = repos.len() < 100;
            all.extend(repos);
            if last {
                break;
            }
        }
        Ok(all)
    }

    /// Adds Loomis's webhook to `full_name` ("owner/name"), signed with `secret`.
    pub async fn add_hook(
        &self,
        token: &str,
        full_name: &str,
        url: &str,
        secret: &str,
    ) -> Result<(), GitHubError> {
        let body = json!({
            "name": "web",
            "active": true,
            "events": EVENTS,
            "config": { "url": url, "content_type": "json", "secret": secret, "insecure_ssl": "0" },
        });
        let response = self
            .http
            .post(Self::at(&self.api, &format!("repos/{full_name}/hooks"))?)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .json(&body)
            .send()
            .await?;
        if response.status() == StatusCode::UNPROCESSABLE_ENTITY {
            // GitHub explains: a hook that exists already, or an address it cannot reach.
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let said = body
                .pointer("/errors/0/message")
                .or_else(|| body.get("message"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("GitHub refused the webhook");
            return Err(GitHubError::Refused(said.to_owned()));
        }
        ok(response).await?;
        Ok(())
    }

    /// Switches the webhook of `full_name` whose address ends in `path` on or off, keeping its
    /// secret; false when the repo has none.
    pub async fn set_hook(
        &self,
        token: &str,
        full_name: &str,
        path: &str,
        active: bool,
    ) -> Result<bool, GitHubError> {
        let Some(hook) = self.hook(token, full_name, path).await? else {
            return Ok(false);
        };
        let body = json!({ "active": active, "events": EVENTS });
        self.change_hook(token, full_name, hook.id, &body).await?;
        Ok(true)
    }

    /// Asks the webhook of `full_name` whose address ends in `path` for the events Loomis reads
    /// today, when an older Loomis asked for fewer.
    pub async fn renew_hook(
        &self,
        token: &str,
        full_name: &str,
        path: &str,
    ) -> Result<(), GitHubError> {
        let Some(hook) = self.hook(token, full_name, path).await? else {
            return Ok(());
        };
        let asked = |event: &&str| hook.events.iter().any(|had| had == event || had == "*");
        if EVENTS.iter().all(asked) {
            return Ok(());
        }
        let body = json!({ "events": EVENTS });
        self.change_hook(token, full_name, hook.id, &body).await
    }

    async fn hook(
        &self,
        token: &str,
        full_name: &str,
        path: &str,
    ) -> Result<Option<Hook>, GitHubError> {
        let url = Self::at(&self.api, &format!("repos/{full_name}/hooks?per_page=100"))?;
        let response = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;
        let found: Vec<Hook> = ok(response).await?.json().await?;
        Ok(found
            .into_iter()
            .find(|hook| hook.config.url.ends_with(path)))
    }

    async fn change_hook(
        &self,
        token: &str,
        full_name: &str,
        hook: u64,
        body: &serde_json::Value,
    ) -> Result<(), GitHubError> {
        let url = Self::at(&self.api, &format!("repos/{full_name}/hooks/{hook}"))?;
        let response = self
            .http
            .patch(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .json(body)
            .send()
            .await?;
        ok(response).await?;
        Ok(())
    }
}

/// `response` if GitHub did as asked, else why not. GitHub uses 403 for a missing right, for too
/// many requests and for an organisation's single sign-on alike; its headers tell them apart.
async fn ok(response: reqwest::Response) -> Result<reqwest::Response, GitHubError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let header = |name: &str| {
        let value = response.headers().get(name)?;
        value.to_str().ok().map(str::to_owned)
    };
    let wait = header("retry-after").and_then(|seconds| seconds.parse::<u64>().ok());
    let limited = wait.is_some() || header("x-ratelimit-remaining").as_deref() == Some("0");
    let said = match status {
        StatusCode::UNAUTHORIZED => return Err(GitHubError::SignedOut),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
            if limited || status == StatusCode::TOO_MANY_REQUESTS =>
        {
            let when = wait.map_or_else(
                || "later".to_owned(),
                |seconds| format!("in {} min", seconds.div_ceil(60).max(1)),
            );
            format!("GitHub got too many requests from you. Try again {when}.")
        }
        StatusCode::FORBIDDEN if header("x-github-sso").is_some() => {
            "This organisation uses single sign-on: allow Loomis for it in your GitHub settings, \
             under Applications."
                .to_owned()
        }
        StatusCode::FORBIDDEN => {
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let message = body.get("message").and_then(serde_json::Value::as_str);
            format!("GitHub refused: {}", message.unwrap_or("not allowed"))
        }
        StatusCode::NOT_FOUND => {
            "GitHub cannot find that repo, or you have no admin rights on it.".to_owned()
        }
        status => return Err(GitHubError::Status(status.as_u16())),
    };
    Err(GitHubError::Refused(said))
}

/// GitHub's device-flow error codes, in words.
fn device_message(error: &str) -> String {
    match error {
        "expired_token" => "The code expired. Start again.".to_owned(),
        "access_denied" => "GitHub sign-in was cancelled.".to_owned(),
        "device_flow_disabled" => "Device sign-in is off for this GitHub app. Its owner turns on \
                                   \"Enable Device Flow\" in the app's settings on GitHub."
            .to_owned(),
        "incorrect_client_credentials" => "This server's GitHub app is not set up.".to_owned(),
        other => format!("GitHub refused: {other}"),
    }
}

#[cfg(test)]
mod tests;

/// GitHub's sign-in endpoints say why they refuse in the body, with a 400: read it either way.
async fn login_answer(response: reqwest::Response) -> Result<serde_json::Value, GitHubError> {
    let status = response.status();
    let body: serde_json::Value = response.json().await.unwrap_or_default();
    if status.is_success() || body.get("error").is_some() {
        Ok(body)
    } else {
        Err(GitHubError::Status(status.as_u16()))
    }
}
