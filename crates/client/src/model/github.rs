//! GitHub: repos connected to projects and the branches, pull requests and commits on issues.
use domain::{IssueId, ProjectId, RepoId};
use protocol::{GitKind, GitLinkRow, Op, RepoRow};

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
        self.shown.git_by_repo.get(&repo).map_or(0, Vec::len)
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
        _ => {}
    }
}
