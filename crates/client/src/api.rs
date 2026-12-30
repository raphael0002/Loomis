//! A small REST client for scripts and agents, over the public API (P2-M10): list, create and
//! move issues with a token. The CLI and the MCP server are thin shells over it.
use domain::{
    IssueId, IssueType, LabelId, Priority, ProjectId, StatusCategory, UserId, WorkflowStateId,
    WorkspaceId,
};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::Auth;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("the server address must start with https://, or http:// on this computer")]
    Address,
    #[error("connection: {0}")]
    Http(#[from] reqwest::Error),
    /// The server answered with an error: its status and text.
    #[error("server refused ({status}): {body}")]
    Refused { status: u16, body: String },
    /// The answer was not what the API promises.
    #[error("unreadable answer: {0}")]
    Unreadable(String),
}

/// One issue as the API returns it.
#[derive(Debug, Clone, Deserialize)]
pub struct Issue {
    pub id: IssueId,
    /// "WEB-12".
    pub key: String,
    pub title: String,
    pub description: String,
    /// The state's name.
    pub state: String,
    /// Absent from servers before it existed.
    #[serde(default)]
    pub state_id: Option<WorkflowStateId>,
    pub state_category: StatusCategory,
    #[serde(rename = "type")]
    pub issue_type: IssueType,
    pub priority: Priority,
    pub assignee: Option<UserId>,
    pub labels: Vec<LabelId>,
    pub due: Option<String>,
    pub estimate: Option<u16>,
    pub logged_minutes: u32,
    pub archived: bool,
    pub triage: bool,
}

/// One API token as listed.
#[derive(Debug, Clone, Deserialize)]
pub struct Token {
    pub id: uuid::Uuid,
    pub name: String,
    pub last_used_ms: Option<i64>,
    pub revoked: bool,
}

/// A token just made: `token` is the secret, shown once.
#[derive(Debug, Clone, Deserialize)]
pub struct MadeToken {
    pub id: uuid::Uuid,
    pub name: String,
    pub token: String,
}

#[derive(Serialize)]
struct NewIssue<'a> {
    project: ProjectId,
    title: &'a str,
}

#[derive(Serialize)]
struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<WorkflowStateId>,
}

/// The API at `base`, signed with `token` (an API token or a session access token).
#[derive(Clone)]
pub struct Api {
    http: Client,
    base: String,
    token: String,
}

impl Api {
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Result<Self, ApiError> {
        let base = base.into();
        // The token goes along with every request, so the address is held to the app's own rule.
        Auth::new(&base).map_err(|_| ApiError::Address)?;
        Ok(Self {
            http: Client::builder().build()?,
            base: base.trim_end_matches('/').to_owned(),
            token: token.into(),
        })
    }

    async fn call<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, ApiError> {
        let response = request.bearer_auth(&self.token).send().await?;
        let status = response.status();
        let text = response.text().await?;
        if !status.is_success() {
            return Err(ApiError::Refused {
                status: status.as_u16(),
                body: text,
            });
        }
        serde_json::from_str(&text).map_err(|error| ApiError::Unreadable(error.to_string()))
    }

    /// Every issue the token's user may see in `workspace`.
    pub async fn list_issues(&self, workspace: WorkspaceId) -> Result<Vec<Issue>, ApiError> {
        self.call(self.http.get(format!(
            "{}/api/v1/workspaces/{workspace}/issues",
            self.base
        )))
        .await
    }

    pub async fn create_issue(
        &self,
        workspace: WorkspaceId,
        project: ProjectId,
        title: &str,
    ) -> Result<Issue, ApiError> {
        self.call(
            self.http
                .post(format!(
                    "{}/api/v1/workspaces/{workspace}/issues",
                    self.base
                ))
                .json(&NewIssue { project, title }),
        )
        .await
    }

    /// Moves `issue` to the end of `state`.
    pub async fn move_issue(
        &self,
        workspace: WorkspaceId,
        issue: IssueId,
        state: WorkflowStateId,
    ) -> Result<Issue, ApiError> {
        self.call(
            self.http
                .patch(format!(
                    "{}/api/v1/workspaces/{workspace}/issues/{issue}",
                    self.base
                ))
                .json(&Changes { state: Some(state) }),
        )
        .await
    }

    /// This user's tokens in `workspace`; never their secrets.
    pub async fn list_tokens(&self, workspace: WorkspaceId) -> Result<Vec<Token>, ApiError> {
        self.call(
            self.http
                .get(format!("{}/api/v1/tokens?workspace={workspace}", self.base)),
        )
        .await
    }

    /// Makes a token for `workspace`; the answer holds its secret once.
    pub async fn create_token(
        &self,
        workspace: WorkspaceId,
        name: &str,
    ) -> Result<MadeToken, ApiError> {
        #[derive(Serialize)]
        struct New<'a> {
            workspace: WorkspaceId,
            name: &'a str,
        }
        self.call(
            self.http
                .post(format!("{}/api/v1/tokens", self.base))
                .json(&New { workspace, name }),
        )
        .await
    }

    /// Revokes one of your tokens.
    pub async fn revoke_token(&self, id: uuid::Uuid) -> Result<(), ApiError> {
        let response = self
            .http
            .delete(format!("{}/api/v1/tokens/{id}", self.base))
            .bearer_auth(&self.token)
            .send()
            .await?;
        if response.status() == StatusCode::NO_CONTENT {
            return Ok(());
        }
        Err(ApiError::Refused {
            status: response.status().as_u16(),
            body: response.text().await.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests;
