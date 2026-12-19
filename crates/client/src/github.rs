//! GitHub from the desktop app: sign in with GitHub's device flow (no client secret on the
//! device), list the repos the person can reach, and add Loomis's webhook to one. The token
//! stays on this device; the Loomis server never sees it.
use std::time::Duration;

use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::json;

/// What Loomis asks GitHub for: private repos, and adding webhooks to them.
const SCOPES: &str = "repo admin:repo_hook";
/// The webhook events Loomis reads.
const EVENTS: [&str; 4] = ["create", "delete", "pull_request", "push"];
/// At most this many pages of 100 repos.
const PAGES: u32 = 10;
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum GitHubError {
    #[error("cannot reach GitHub: {0}")]
    Http(#[from] reqwest::Error),
    #[error("GitHub answered {0}")]
    Status(u16),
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
    pub(crate) fn with_bases(login: &str, api: &str) -> Result<Self, GitHubError> {
        let bad = |_| GitHubError::Refused("bad GitHub address".to_owned());
        let http = reqwest::Client::builder()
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

    /// Checks at GitHub's pace until the person approves, refuses or the code expires.
    pub async fn wait(&self, client_id: &str, device: &Device) -> Result<String, GitHubError> {
        let mut interval = device.interval.max(1);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(device.expires_in);
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            match self.poll(client_id, device).await? {
                Poll::Pending => {}
                Poll::SlowDown(next) => interval = next.max(interval),
                Poll::Token(token) => return Ok(token),
                Poll::Failed(said) => return Err(GitHubError::Refused(said)),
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
            let repos: Vec<GitHubRepo> = ok(response)?.json().await?;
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
        ok(response)?;
        Ok(())
    }
}

fn ok(response: reqwest::Response) -> Result<reqwest::Response, GitHubError> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(GitHubError::Refused(
            "GitHub no longer accepts this sign-in. Connect GitHub again.".to_owned(),
        )),
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Err(GitHubError::Refused(
            "GitHub says you may not do that on this repo: it needs admin rights.".to_owned(),
        )),
        status => Err(GitHubError::Status(status.as_u16())),
    }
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
