//! Sign-in messages. They travel as JSON over HTTPS, outside the sync stream. Types that carry
//! secrets do not implement `Debug`, so they cannot end up in logs.
use domain::{
    ChannelId, FolderId, IssueId, PictureId, ProjectId, UserId, WorkspaceId, WorkspaceRole,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Secret;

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
    /// Google only: whom its account sheet in the Android app makes the statement for. None, as
    /// from an older server: the browser it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_client_id: Option<String>,
    /// Whether it checks that a statement of Google's was made for it, see [`meant_for`].
    #[serde(default)]
    pub bound: bool,
}

/// How the secrets of a sign-in begin that say which server it is for. [`meant_for`] tells the rest.
pub const MEANT: &str = "loomis-2.";

/// The text whose SHA-256, in base64url, follows [`MEANT`]: a random `seed`, the origin of the server
/// that the app talks to, and that server's `number`, if there is one. A server sees from it that
/// somebody else was given a sign-in and hands it on.
pub fn meant_for(seed: &str, origin: &str, number: &str) -> String {
    format!("{seed}\n{origin}\n{number}")
}

/// `POST /auth/google/number`: what the next statement of Google's has to hold. Good for five
/// minutes and one sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInNumber {
    pub nonce: String,
}

/// `POST /auth/google`: the statement of Google's account sheet; answered with `Tokens`.
#[derive(Serialize, Deserialize)]
pub struct StatementRequest {
    pub id_token: String,
    pub device_name: String,
    /// What the statement's nonce was made of. None from an app that let it hold the number itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<Made>,
}

/// The parts of a nonce, see [`meant_for`].
#[derive(Serialize, Deserialize)]
pub struct Made {
    pub seed: String,
    pub number: String,
}

#[derive(Serialize, Deserialize)]
pub struct SignInRequest {
    pub provider: Provider,
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub nonce: String,
    pub device_name: String,
    /// What the verifier was made of, see [`meant_for`]. None from an app before that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<String>,
}

/// Longest token of a phone's app a server keeps.
pub const PUSH_TOKEN_MAX: usize = 4096;

/// `PUT /push-device`: where Firebase reaches the app this person is signed in to.
#[derive(Serialize, Deserialize)]
pub struct PushDevice {
    pub token: String,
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
    /// Those they were suspended or banned from, to say why they are not in the list above.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<ClosedWorkspace>,
}

/// A workspace someone was suspended or banned from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedWorkspace {
    pub id: WorkspaceId,
    pub name: String,
    pub banned: bool,
    /// When a ban ends by itself. Server time, milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MyWorkspace {
    pub id: WorkspaceId,
    pub name: String,
    pub slug: String,
    pub role: WorkspaceRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureId>,
    /// The number of its look, which is shown when it has no picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<u8>,
    /// What it takes to open it, when this sign-in does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Needs>,
}

/// What somebody has to do before a workspace of theirs opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Needs {
    /// Use an address of the workspace's company.
    OtherAddress,
    /// Sign in with a method the workspace allows.
    OtherMethod,
    SignInAgain,
    SecondStep,
}

/// The header of a refused `/sync` that names what the workspace needs.
pub const NEEDS: &str = "loomis-needs";

impl Needs {
    pub const ALL: [Self; 4] = [
        Self::OtherAddress,
        Self::OtherMethod,
        Self::SignInAgain,
        Self::SecondStep,
    ];

    /// As the header names it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::OtherAddress => "other_address",
            Self::OtherMethod => "other_method",
            Self::SignInAgain => "sign_in_again",
            Self::SecondStep => "second_step",
        }
    }

    /// For the person it keeps out.
    pub const fn said(self) -> &'static str {
        match self {
            Self::OtherAddress => {
                "This workspace takes only its own email addresses. Sign in with one of those."
            }
            Self::OtherMethod => {
                "This workspace no longer takes the way you signed in. Sign in another way."
            }
            Self::SignInAgain => "This workspace asks you to sign in again.",
            Self::SecondStep => {
                "This workspace asks for a second step. Confirm it with your code app."
            }
        }
    }
}

/// `GET /auth/second-step`: the caller's six-digit codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondStep {
    /// Whether this server can keep them.
    pub offered: bool,
    pub on: bool,
    /// Whether this sign-in passed it.
    pub passed: bool,
    /// How many spare codes are left.
    pub spare: u8,
}

/// `POST /auth/second-step`: what an app that makes codes is given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondStepSecret {
    /// To type into the app.
    pub secret: Secret,
    /// The same as a link, which such an app opens.
    pub link: Secret,
}

/// `PUT /auth/second-step` checks a code, `DELETE` turns the second step off with one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondStepCode {
    pub code: Secret,
}

/// The answer to a right code: the spare codes after the first, which are never shown again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondStepCodes {
    #[serde(default)]
    pub spare: Vec<Secret>,
}

/// What `POST /attachments` stores a file on: an issue, the project itself as a document, one of
/// its folders, or a chat channel for a message still to be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachTo {
    Issue(IssueId),
    Project(ProjectId),
    Folder(FolderId),
    Channel(ChannelId),
}

impl AttachTo {
    /// The upload's query parameter: its name and value.
    #[must_use]
    pub fn query(self) -> (&'static str, String) {
        match self {
            Self::Issue(issue) => ("issue", issue.to_string()),
            Self::Project(project) => ("project", project.to_string()),
            Self::Folder(folder) => ("folder", folder.to_string()),
            Self::Channel(channel) => ("channel", channel.to_string()),
        }
    }
}

/// `GET /attachments/{id}/link`: a download path on the server, valid for a few minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentLink {
    pub path: String,
}

/// What an entry of the audit log is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditKind {
    Role,
    Member,
    /// Asked for, it finds the sign-ins too.
    Security,
    /// Someone took private data out, or opened it.
    Private,
    SignIn,
    /// Projects, tasks, rates and connections that were taken away, brought back or changed.
    Work,
    /// A kind from a newer server.
    #[serde(other)]
    Unknown,
}

impl AuditKind {
    /// As it is stored and asked for.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Role => "role",
            Self::Member => "member",
            Self::Security => "security",
            Self::Private => "private",
            Self::SignIn => "sign_in",
            Self::Work => "work",
            Self::Unknown => "unknown",
        }
    }
}

/// `GET /workspaces/{id}/audit`: which entries, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditQuery {
    pub kind: Option<AuditKind>,
    /// Text in the entry, the device, the address, or the name or mail address of who did it.
    pub q: Option<String>,
    /// The last entry of the page before.
    pub before: Option<Uuid>,
    /// The newest entry of the first page: what came after it is left out, so that pages stay as
    /// they are while somebody turns them.
    pub upto: Option<Uuid>,
    /// How many entries the pages before this one hold.
    pub skip: Option<u32>,
    /// How many entries a page holds: 50, and 100 at most.
    pub limit: Option<u16>,
    /// Only what this person did.
    pub person: Option<UserId>,
    /// Only entries from here on, and before the other, in milliseconds since 1970.
    pub from_ms: Option<i64>,
    pub until_ms: Option<i64>,
    /// Only what was done from this address.
    pub ip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    /// Whether older ones follow.
    pub more: bool,
    /// How many of each kind there are, whichever kind was asked for; not with a page asked for by
    /// the entry `before` it.
    #[serde(default)]
    pub counts: Vec<AuditCount>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditCount {
    pub kind: AuditKind,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: Uuid,
    /// Milliseconds since 1970.
    pub at_ms: i64,
    /// `None` when nobody signed in did it.
    pub actor: Option<UserId>,
    pub kind: AuditKind,
    pub what: String,
    /// Empty when it was not done from a named device.
    pub device: String,
    /// The app and its version, as it names itself: "Loomis/0.4.0 (windows)". Empty when unknown.
    #[serde(default)]
    pub app: String,
    /// The internet address it was done from.
    #[serde(default)]
    pub ip: Option<String>,
    /// What the person had signed in with.
    #[serde(default)]
    pub provider: Option<Provider>,
    /// The sign-in it was done from.
    #[serde(default)]
    pub session: Option<Uuid>,
}

impl AuditEntry {
    /// "Loomis 0.4.0 on Windows" for "Loomis/0.4.0 (windows)"; anything else as it is.
    pub fn app_text(&self) -> String {
        let parts = self
            .app
            .strip_suffix(')')
            .and_then(|app| app.split_once(" ("));
        let Some((name, system)) = parts else {
            return self.app.clone();
        };
        let system = match system {
            "windows" => "Windows",
            "macos" => "macOS",
            "linux" => "Linux",
            "android" => "Android",
            "ios" => "iOS",
            other => other,
        };
        format!("{} on {system}", name.replacen('/', " ", 1))
    }
}

/// `GET /workspaces/{id}/invite-link`: the page where people of the company ask to join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteLink {
    /// `None` while it is off or has run out.
    pub url: Option<String>,
    /// Whose addresses may use it; `None` when the owner's is at a public mail service, and then
    /// it cannot be turned on.
    pub domain: Option<String>,
    /// Milliseconds since 1970.
    pub expires_ms: Option<i64>,
}

/// `PUT /workspaces/{id}/invite-link`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InviteLinkChange {
    /// Works for another `domain::INVITE_DAYS` days; one that is on keeps its address.
    On,
    Off,
    /// Another address in place of the one that is on, which stops working.
    Reset,
}

/// `GET /sessions`: one of the caller's own live sign-ins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRow {
    pub id: Uuid,
    /// Empty when the device gave no name.
    pub device: String,
    /// Milliseconds since 1970.
    pub created_ms: i64,
    pub last_used_ms: i64,
    /// The one that asked.
    pub current: bool,
}

/// `GET` and `PUT /workspaces/{workspace}/email`: what the caller wants email about, for notices
/// they did not read in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four switches, as the page shows them"
)]
pub struct EmailChoices {
    pub tasks: bool,
    pub chat: bool,
    pub github: bool,
    pub timesheets: bool,
}

/// `POST /workspaces`: a new workspace, owned by the caller. The answer is its `MyWorkspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWorkspace {
    pub name: String,
    /// The number of its look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<u8>,
}

/// `POST /api/v1/tokens`: a token that acts as the caller in one workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewApiToken {
    pub workspace: WorkspaceId,
    pub name: String,
}

/// The answer to it, the only time the token itself is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeApiToken {
    pub id: Uuid,
    pub name: String,
    pub token: Secret,
}

/// `GET /api/v1/tokens`: one of the caller's own tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiTokenRow {
    pub id: Uuid,
    pub name: String,
    /// Milliseconds since 1970; `None` until it is used.
    pub last_used_ms: Option<i64>,
    pub revoked: bool,
    /// When it ends by itself; tokens from before that was so have no end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<i64>,
}

/// `POST /api/v1/workspaces/{id}/projects/{id}/import`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRequest {
    /// `domain::ImportFormat::name`.
    pub format: String,
    pub csv: String,
}

/// What an import did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportDone {
    pub made: u32,
    /// Rows that were imported before and are kept as they are.
    pub kept: u32,
}

#[cfg(test)]
mod tests;
