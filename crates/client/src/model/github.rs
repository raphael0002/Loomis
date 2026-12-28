//! GitHub: repos connected to projects and the branches, pull requests and commits on issues.
use domain::{GitLinkId, IssueId, ProjectId, RepoId};
use protocol::{GitKind, GitLinkRow, GitState, Op, RepoRow};
use uuid::Uuid;

use super::{Model, Rows};

impl Model {
    /// The project's connected repos, by name.
    pub fn repos(&self, project: ProjectId) -> Vec<&RepoRow> {
        let mut repos: Vec<&RepoRow> = self
            .shown
            .repos
            .values()
            .filter(|repo| repo.project == project && !repo.archived)
            .collect();
        repos.sort_by(|a, b| a.full_name.cmp(&b.full_name));
        repos
    }

    pub fn repo(&self, id: RepoId) -> Option<&RepoRow> {
        self.shown.repos.get(&id)
    }

    /// Whether the server has answered every connect and disconnect of the repo.
    pub fn repo_settled(&self, id: RepoId) -> bool {
        !self.unacked().any(|mutation| {
            matches!(&mutation.op,
                Op::ConnectRepo { id: repo, .. } | Op::ArchiveRepo { id: repo, .. } if *repo == id)
        })
    }

    /// What GitHub links to the issue: pull requests, then branches, then commits, newest first.
    pub fn git_links(&self, issue: IssueId) -> Vec<&GitLinkRow> {
        let rank = |kind: GitKind| match kind {
            GitKind::Pull => 0,
            GitKind::Branch => 1,
            GitKind::Commit | GitKind::Unknown => 2,
        };
        let mut links: Vec<&GitLinkRow> =
            self.shown
                .git_by_issue
                .get(&issue)
                .map_or_else(Vec::new, |ids| {
                    ids.iter()
                        .filter_map(|id| self.shown.git_links.get(id))
                        .filter(|link| !link.archived)
                        .collect()
                });
        links.sort_by(|a, b| {
            rank(a.kind)
                .cmp(&rank(b.kind))
                .then(b.updated_ms.cmp(&a.updated_ms))
                .then(a.external.cmp(&b.external))
        });
        links
    }

    /// Every branch, pull request and commit linked to the project's issues, newest first.
    pub fn git_activity(&self, project: ProjectId) -> Vec<&GitLinkRow> {
        let mut links: Vec<&GitLinkRow> = self
            .shown
            .git_links
            .values()
            .filter(|link| link.project == project)
            .collect();
        links.sort_by(|a, b| {
            b.updated_ms
                .cmp(&a.updated_ms)
                .then(a.external.cmp(&b.external))
        });
        links
    }

    /// How many branches, pull requests and commits the repo links to issues.
    pub fn repo_link_count(&self, repo: RepoId) -> usize {
        let links = self.shown.git_by_repo.get(&repo).into_iter().flatten();
        links
            .filter_map(|id| self.shown.git_links.get(id))
            .filter(|link| !link.archived)
            .count()
    }

    /// The change that links `external` to the issue: the link it had before, put back, or a new
    /// one. `None` when it is linked already.
    pub fn link_git(
        &self,
        issue: IssueId,
        (repo, kind, external): (RepoId, GitKind, &str),
        title: &str,
        state: GitState,
    ) -> Option<Op> {
        let links = self.shown.git_by_issue.get(&issue).into_iter().flatten();
        let had = links
            .filter_map(|id| self.shown.git_links.get(id))
            .find(|link| (link.repo, link.kind, link.external.as_str()) == (repo, kind, external));
        match had {
            Some(link) if !link.archived => None,
            Some(link) => Some(Op::ArchiveGitLink {
                id: link.id,
                archived: false,
            }),
            None => Some(Op::LinkGit {
                id: GitLinkId::from_uuid(Uuid::now_v7()),
                issue,
                repo,
                kind,
                external: external.to_owned(),
                title: title.to_owned(),
                state,
            }),
        }
    }

    /// Undo for a connect is disconnecting; for a disconnect, connecting again.
    pub(super) fn repo_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::ConnectRepo { id, .. } => Some(Op::ArchiveRepo {
                id: *id,
                archived: true,
            }),
            Op::ArchiveRepo { id, .. } => Some(Op::ArchiveRepo {
                id: *id,
                archived: self.shown.repos.get(id)?.archived,
            }),
            Op::LinkGit { id, .. } => Some(Op::ArchiveGitLink {
                id: *id,
                archived: true,
            }),
            Op::ArchiveGitLink { id, .. } => Some(Op::ArchiveGitLink {
                id: *id,
                archived: self.shown.git_links.get(id)?.archived,
            }),
            _ => None,
        }
    }
}

/// A connect never overwrites a repo the server already confirmed.
pub(super) fn apply_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::ConnectRepo {
            id,
            project,
            full_name,
            ..
        } => {
            rows.repos.entry(*id).or_insert_with(|| RepoRow {
                id: *id,
                project: *project,
                full_name: domain::repo_name(full_name).unwrap_or(full_name).to_owned(),
                archived: false,
                last_delivery_ms: None,
                last_error: None,
                last_error_ms: None,
            });
        }
        Op::ArchiveRepo { id, archived } => {
            if let Some(repo) = rows.repos.get_mut(id) {
                repo.archived = *archived;
            }
        }
        Op::LinkGit {
            id,
            issue,
            repo,
            kind,
            external,
            title,
            state,
        } => {
            let (Some(on), Some(of)) = (rows.issues.get(issue), rows.repos.get(repo)) else {
                return;
            };
            if rows.git_links.contains_key(id) {
                return;
            }
            let page = match kind {
                GitKind::Pull => "pull",
                GitKind::Commit => "commit",
                GitKind::Branch | GitKind::Unknown => "tree",
            };
            let link = GitLinkRow {
                id: *id,
                issue: *issue,
                project: on.project,
                repo: *repo,
                kind: *kind,
                external: external.clone(),
                title: title.clone(),
                url: format!("https://github.com/{}/{page}/{external}", of.full_name),
                state: *state,
                updated_ms: crate::now_ms(),
                archived: false,
                checks: None,
            };
            rows.keep_git_link(link);
        }
        Op::ArchiveGitLink { id, archived } => {
            if let Some(link) = rows.git_links.get_mut(id) {
                link.archived = *archived;
            }
        }
        _ => {}
    }
}
