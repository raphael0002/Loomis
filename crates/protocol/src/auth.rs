//! Sign-in messages. They travel as JSON over HTTPS, outside the sync stream. Types that carry
//! secrets do not implement `Debug`, so they cannot end up in logs.
use domain::{IssueId, ProjectId, UserId, WorkspaceId, WorkspaceRole};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Microsoft,
    GitHub,
}

impl Provider {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Microsoft => "Microsoft",
            Self::GitHub => "GitHub",
        }
    }
}

/// Where the client sends the browser; served by the Loomis server so clients need no config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    pub provider: Provider,
    pub authorize_url: String,
    pub client_id: String,
    /// Every provider this server signs in with; `?provider=` picks one. Older servers send
    /// none, meaning only `provider`.
    #[serde(default)]
    pub available: Vec<Provider>,
    /// The exact redirect a provider registered (GitHub matches it as a string); the client
    /// listens on its port and sends it back unchanged. None: any loopback port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct SignInRequest {
    pub provider: Provider,
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub nonce: String,
    pub device_name: String,
}

#[derive(Serialize, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Serialize, Deserialize)]
pub struct Tokens {
    pub user: UserId,
    pub access_token: String,
    pub access_expires_in: u32,
    pub refresh_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub user: UserId,
    pub name: String,
    pub email: String,
    /// Workspaces the user is an active member of; the client picks one to sync.
    #[serde(default)]
    pub workspaces: Vec<MyWorkspace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MyWorkspace {
    pub id: WorkspaceId,
    pub name: String,
    pub slug: String,
    pub role: WorkspaceRole,
}

/// What `POST /attachments` stores a file on: an issue, or the project itself as a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachTo {
    Issue(IssueId),
    Project(ProjectId),
}

impl AttachTo {
    /// The upload's query parameter: its name and value.
    #[must_use]
    pub fn query(self) -> (&'static str, String) {
        match self {
            Self::Issue(issue) => ("issue", issue.to_string()),
            Self::Project(project) => ("project", project.to_string()),
        }
    }
}

/// `GET /attachments/{id}/link`: a download path on the server, valid for a few minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentLink {
    pub path: String,
}
