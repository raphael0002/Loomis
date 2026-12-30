//! Connecting GitHub repos to projects (P1-M22). The secret is stored once and never streamed.
use domain::{Action, GitLinkId, IssueId, ProjectId, RepoId, Target, can, repo_name, valid_secret};
use protocol::{GitKind, GitState, Op, RejectCode, RepoRow, Row};

use super::{MutationError, Write, reject, visibility_only};
use crate::{
    audit::Kind,
    db::{self, RepoRecord},
    github::{EXTERNAL_MAX, TITLE_MAX, commit_id, url_path},
};

/// Longest page path of a link: with a repo's address before it, it fits the column.
const PATH_MAX: usize = 340;

impl Write {
    pub(super) async fn github_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::ConnectRepo {
                id,
                project,
                full_name,
                secret,
            } => {
                self.connect_repo(id, project, &full_name, secret.expose())
                    .await
            }
            Op::ArchiveRepo { id, archived } => self.archive_repo(id, archived).await,
            Op::LinkGit {
                id,
                issue,
                repo,
                kind,
                external,
                title,
                state,
            } => {
                let place = place(kind, &external, state).ok_or(reject(RejectCode::Invalid))?;
                self.link_git(id, issue, repo, &place, &title).await
            }
            Op::ArchiveGitLink { id, archived } => self.archive_git_link(id, archived).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Project managers connect a repo; the same repo twice in one project is a conflict.
    async fn connect_repo(
        &mut self,
        id: RepoId,
        project: ProjectId,
        full_name: &str,
        secret: &str,
    ) -> Result<(), MutationError> {
        let full_name = repo_name(full_name).ok_or(reject(RejectCode::Invalid))?;
        if !valid_secret(secret) {
            return Err(reject(RejectCode::Invalid));
        }
        let (actor, visibility) = self.in_project(project).await?;
        if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "INSERT INTO github_repos (id, workspace_id, project_id, full_name, secret, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6)",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            full_name,
            secret,
            self.actor.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::Repo(RepoRow {
            id,
            project,
            full_name: full_name.to_owned(),
            archived: false,
            last_delivery_ms: None,
            last_error: None,
            last_error_ms: None,
        });
        let name = self.project_name(project).await?;
        let what = format!("Connected {full_name} to the project {name}");
        self.audit(Kind::Work, &what).await?;
        self.log(project, row, id.as_uuid(), "insert").await
    }

    /// Disconnecting stops its deliveries at once; links already made stay on their issues.
    async fn archive_repo(&mut self, id: RepoId, archived: bool) -> Result<(), MutationError> {
        // github_repos has no row-level security, so the workspace is named here.
        let found = sqlx::query!(
            "SELECT project_id FROM github_repos \
             WHERE id = $1 AND workspace_id = $2 FOR UPDATE",
            id.as_uuid(),
            self.workspace.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(found.project_id);
        let (actor, visibility) = self.in_project(project).await?;
        if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        let repo = sqlx::query_as!(
            RepoRecord,
            r#"UPDATE github_repos
               SET archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END
               WHERE id = $1
               RETURNING id, project_id, full_name, archived_at IS NOT NULL AS "archived!",
                   (extract(epoch FROM last_delivery_at) * 1000)::bigint AS last_delivery_ms,
                   last_error, (extract(epoch FROM last_error_at) * 1000)::bigint AS last_error_ms"#,
            id.as_uuid(),
            archived
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let name = self.project_name(project).await?;
        let what = if archived {
            format!("Disconnected {} from the project {name}", repo.full_name)
        } else {
            format!("Connected {} to the project {name}", repo.full_name)
        };
        self.audit(Kind::Work, &what).await?;
        self.log(project, Row::Repo(repo.into()), id.as_uuid(), "update")
            .await
    }

    /// Whoever may edit the issue links something of a repo connected to its project. Linking what
    /// is linked already changes nothing, and what was taken away comes back.
    async fn link_git(
        &mut self,
        id: GitLinkId,
        issue: IssueId,
        repo: RepoId,
        place: &Place<'_>,
        title: &str,
    ) -> Result<(), MutationError> {
        let project = self.issue_to_link(issue).await?;
        let name = sqlx::query_scalar!(
            "SELECT full_name FROM github_repos \
             WHERE id = $1 AND workspace_id = $2 AND project_id = $3 AND archived_at IS NULL",
            repo.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let title = Some(title.trim()).filter(|title| !title.is_empty());
        let title: String = title
            .unwrap_or(place.external)
            .chars()
            .take(TITLE_MAX)
            .collect();
        let link = sqlx::query_scalar!(
            "INSERT INTO git_links (id, workspace_id, project_id, issue_id, repo_id, kind, \
                 external, title, url, state) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (issue_id, repo_id, kind, external) DO UPDATE SET archived_at = NULL \
             RETURNING id",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            issue.as_uuid(),
            repo.as_uuid(),
            place.kind,
            place.external,
            title,
            format!("https://github.com/{name}/{}", place.path),
            place.state
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::GitLink(db::git_link(&mut *self.tx, link).await?);
        self.log(project, row, link, "update").await
    }

    async fn archive_git_link(
        &mut self,
        id: GitLinkId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let issue = sqlx::query_scalar!(
            "SELECT issue_id FROM git_links WHERE id = $1 FOR UPDATE",
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = self.issue_to_link(IssueId::from_uuid(issue)).await?;
        sqlx::query!(
            "UPDATE git_links SET archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END \
             WHERE id = $1",
            id.as_uuid(),
            archived
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::GitLink(db::git_link(&mut *self.tx, id.as_uuid()).await?);
        self.log(project, row, id.as_uuid(), "update").await
    }

    /// The project of an issue whose links the actor may change.
    async fn issue_to_link(&mut self, issue: IssueId) -> Result<ProjectId, MutationError> {
        let (project, assignee) = self.issue_owner(issue).await?;
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee,
        };
        if can(&actor, Action::EditIssue, &target) {
            Ok(project)
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }
}

/// Something in a repo as a link stores it, with the path of its page there.
struct Place<'a> {
    kind: &'static str,
    external: &'a str,
    path: String,
    state: &'static str,
}

/// `None` when `external` cannot be a thing of its kind, or the kind or state is a newer app's.
fn place(kind: GitKind, external: &str, state: GitState) -> Option<Place<'_>> {
    let (kind, path) = match kind {
        GitKind::Pull => {
            let number = external.parse::<u64>().ok().filter(|number| *number > 0)?;
            (number.to_string() == external).then(|| ("pull", format!("pull/{number}")))?
        }
        GitKind::Branch => {
            let odd = |c: char| c.is_whitespace() || c.is_control();
            let named = (1..=EXTERNAL_MAX).contains(&external.chars().count());
            (named && !external.contains(odd) && !external.contains(".."))
                .then(|| ("branch", format!("tree/{}", url_path(external))))?
        }
        GitKind::Commit => commit_id(external).then(|| ("commit", format!("commit/{external}")))?,
        GitKind::Unknown => return None,
    };
    if path.len() > PATH_MAX {
        return None;
    }
    let state = match state {
        GitState::Open => "open",
        GitState::Draft => "draft",
        GitState::Merged => "merged",
        GitState::Closed => "closed",
        GitState::Unknown => return None,
    };
    Some(Place {
        kind,
        external,
        path,
        state,
    })
}
