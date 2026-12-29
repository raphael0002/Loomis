//! What GitHub has of a task and of a project.
use domain::{Day, GitLinkId, IssueId, ProjectId, RepoId};
use protocol::{GitChecks, GitKind, GitState};
use serde::{Deserialize, Serialize};

use super::ProjectRef;

/// Calls about GitHub, told apart by the same tag. Those that ask GitHub itself do so with this
/// person's own sign-in there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum GitHubCall {
    /// Replies whether this phone is signed in to GitHub.
    GitHubAccount,
    /// Replies with a `GitHubCode` to enter on GitHub.
    GitHubSignIn,
    /// Replies once the code was entered and GitHub let this phone in.
    GitHubWait,
    /// Gives up on the code.
    GitHubStop,
    GitHubSignOut,
    /// Replies with the repositories this person has on GitHub, as `GitHubChoice`.
    GitHubRepos {
        project: ProjectId,
    },
    /// Connects a repository to a project, with its webhook.
    ConnectRepo {
        project: ProjectId,
        name: String,
    },
    /// Replies with what is left to do on GitHub, if anything is.
    DisconnectRepo {
        id: RepoId,
    },
    /// Replies with the pull requests and branches a task can be linked to, as `GitFound`.
    FindGit {
        task: IssueId,
    },
    LinkGit {
        task: IssueId,
        found: GitFound,
    },
    /// Links what an address on GitHub is of.
    LinkAddress {
        task: IssueId,
        address: String,
    },
    /// Makes the task's branch on GitHub and links it. Replies with its name.
    MakeBranch {
        task: IssueId,
        repo: RepoId,
    },
    UnlinkGit {
        task: IssueId,
        id: GitLinkId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubCode {
    pub code: String,
    /// Where to enter it.
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubChoice {
    pub name: String,
    pub about: Option<String>,
    pub private: bool,
    /// Whether this person may add a webhook to it, which connecting takes.
    pub admin: bool,
    pub connected: bool,
}

/// Something on GitHub that a task can be linked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFound {
    pub repo: RepoId,
    pub kind: GitKind,
    /// The branch name, pull request number or commit hash.
    pub external: String,
    #[serde(default)]
    pub title: String,
    pub state: GitState,
}

/// What GitHub links to a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskGitData {
    pub task: IssueId,
    /// Pull requests, then branches, then commits, the newest first.
    pub links: Vec<GitLine>,
    /// The repositories of its project.
    pub repos: Vec<RepoRef>,
    /// What a branch for it is called.
    pub branch: String,
    pub can_link: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRef {
    pub id: RepoId,
    pub name: String,
}

/// The repositories of a project, and what happened in them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubData {
    pub today: Day,
    pub project: ProjectRef,
    pub repos: Vec<Repo>,
    /// The newest first.
    pub lines: Vec<GitLine>,
    pub can_connect: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: RepoId,
    pub name: String,
    /// When GitHub last sent something.
    pub heard_ms: Option<i64>,
    /// Why what GitHub sent last was not taken.
    pub trouble: Option<String>,
}

/// A pull request, branch or commit that names a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLine {
    pub id: GitLinkId,
    pub kind: GitKind,
    pub external: String,
    pub title: String,
    pub url: String,
    pub state: GitState,
    pub checks: Option<GitChecks>,
    pub updated_ms: i64,
    pub task: IssueId,
    /// "WEB-12".
    pub key: String,
}
