//! What GitHub has of a task and of a project.
use domain::{Action, HookHealth, IssueId, ProjectId, branch_name};
use protocol::{GitLinkRow, RepoRow};

use super::{View, issue_key, project_ref};
use crate::message::{GitHubData, GitLine, Repo, RepoRef, TaskGitData};

/// How much of a project's activity a phone shows.
const LINES: usize = 200;

impl View<'_> {
    pub(super) fn task_git(&self, id: IssueId) -> Option<TaskGitData> {
        let issue = self.model.issue(id)?;
        let project = self.model.project(issue.project)?;
        let repos = self.model.repos(issue.project).into_iter();
        let links = self.model.git_links(id).into_iter();
        Some(TaskGitData {
            task: id,
            links: links.filter_map(|link| self.git_line(link)).collect(),
            repos: repos
                .map(|repo| RepoRef {
                    id: repo.id,
                    name: repo.full_name.clone(),
                })
                .collect(),
            branch: branch_name(&project.key, issue.number, &issue.title),
            can_link: !issue.archived && self.may(issue.project, issue.assignee, Action::EditIssue),
        })
    }

    pub(super) fn github(&self, id: ProjectId) -> Option<GitHubData> {
        let row = self.model.project(id)?;
        let activity = self.model.git_activity(id).into_iter();
        Some(GitHubData {
            today: self.today,
            project: project_ref(row),
            repos: self.model.repos(id).into_iter().map(repo).collect(),
            lines: activity
                .filter(|link| !link.archived)
                .filter_map(|link| self.git_line(link))
                .take(LINES)
                .collect(),
            can_connect: !row.archived && self.may(id, None, Action::ManageProject),
        })
    }

    fn git_line(&self, link: &GitLinkRow) -> Option<GitLine> {
        let issue = self.model.issue(link.issue)?;
        let project = self.model.project(issue.project)?;
        Some(GitLine {
            id: link.id,
            kind: link.kind,
            external: link.external.clone(),
            title: link.title.clone(),
            url: link.url.clone(),
            state: link.state,
            checks: link.checks,
            updated_ms: link.updated_ms,
            task: issue.id,
            key: issue_key(project, issue),
        })
    }
}

fn repo(row: &RepoRow) -> Repo {
    let health = HookHealth {
        delivered_ms: row.last_delivery_ms,
        failed_ms: row.last_error_ms,
    };
    Repo {
        id: row.id,
        name: row.full_name.clone(),
        heard_ms: row.last_delivery_ms,
        trouble: row.last_error.clone().filter(|_| health.failing()),
    }
}
