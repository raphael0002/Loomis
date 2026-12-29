//! Linking tasks to GitHub, and projects to its repositories.
use client::{Engine, GitHubPull, Model};
use domain::{
    Action, GitLinkId, GitPlace, IssueId, ProjectId, RepoId, branch_name, git_address, repo_name,
};
use protocol::{GitKind, GitState, Op, RepoRow, Secret};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, permit};
use crate::{message::GitFound, screens::View};

const NO_REPO: &str = "Somebody disconnected that repository.";

impl GitFound {
    pub(crate) fn pull(repo: RepoId, pull: GitHubPull) -> Self {
        Self {
            repo,
            kind: GitKind::Pull,
            external: pull.number.to_string(),
            state: if pull.merged() {
                GitState::Merged
            } else if pull.closed() {
                GitState::Closed
            } else if pull.draft {
                GitState::Draft
            } else {
                GitState::Open
            },
            title: pull.title,
        }
    }

    pub(crate) fn branch(repo: RepoId, name: String) -> Self {
        Self {
            repo,
            kind: GitKind::Branch,
            external: name.clone(),
            title: name,
            state: GitState::Open,
        }
    }
}

/// The repositories of the project of `task`, when this person may link it.
pub(crate) fn task_repos(engine: &Engine, task: IssueId) -> Result<Vec<(RepoId, String)>, String> {
    let model = engine.model();
    let row = permit(&model, &View::new(&model), task, Action::EditIssue)?;
    let repos = model.repos(row.project).into_iter();
    Ok(repos
        .map(|repo| (repo.id, repo.full_name.clone()))
        .collect())
}

/// What the branch of `task` is called, and the repository it goes in.
pub(crate) fn branch_in(
    engine: &Engine,
    task: IssueId,
    repo: RepoId,
) -> Result<(String, String), String> {
    let model = engine.model();
    let row = permit(&model, &View::new(&model), task, Action::EditIssue)?;
    let project = model.project(row.project).ok_or(GONE)?;
    let repo = live(&model, repo).filter(|repo| repo.project == row.project);
    let name = branch_name(&project.key, row.number, &row.title);
    Ok((name, repo.ok_or(NO_REPO)?.full_name.clone()))
}

/// What `address` is of, with the name of its repository.
pub(crate) fn found_at(
    engine: &Engine,
    task: IssueId,
    address: &str,
) -> Result<(GitFound, String), String> {
    let (name, place) = git_address(address)
        .ok_or("That is not the address of a pull request, branch or commit on GitHub.")?;
    let repos = task_repos(engine, task)?.into_iter();
    let (repo, full) = repos
        .into_iter()
        .find(|(_, connected)| connected.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("{name} is not connected to this project."))?;
    let (kind, external) = match place {
        GitPlace::Pull(number) => (GitKind::Pull, number),
        GitPlace::Branch(branch) => (GitKind::Branch, branch),
        GitPlace::Commit(id) => (GitKind::Commit, id),
    };
    let found = GitFound {
        repo,
        kind,
        external: external.to_owned(),
        title: String::new(),
        state: GitState::Open,
    };
    Ok((found, full))
}

/// Links `task` to `found`; nothing when it is linked already.
pub(crate) fn link_git(
    engine: &Engine,
    task: IssueId,
    found: &GitFound,
) -> Result<Option<Op>, String> {
    let model = engine.model();
    let row = permit(&model, &View::new(&model), task, Action::EditIssue)?;
    live(&model, found.repo)
        .filter(|repo| repo.project == row.project)
        .ok_or(NO_REPO)?;
    let place = (found.repo, found.kind, found.external.as_str());
    Ok(model.link_git(task, place, &found.title, found.state))
}

pub(crate) fn unlink_git(engine: &Engine, task: IssueId, id: GitLinkId) -> Result<Op, String> {
    let model = engine.model();
    permit(&model, &View::new(&model), task, Action::EditIssue)?;
    if model.git_links(task).iter().any(|link| link.id == id) {
        Ok(Op::ArchiveGitLink { id, archived: true })
    } else {
        Err(GONE.into())
    }
}

/// Whether this person may connect repositories to `project`.
pub(crate) fn may_connect(engine: &Engine, project: ProjectId) -> Result<(), String> {
    let model = engine.model();
    if View::new(&model).may(project, None, Action::ManageProject) {
        Ok(())
    } else {
        Err(NOT_ALLOWED.into())
    }
}

/// The write that connects `name`, with the secret its webhook has to sign with.
pub(crate) fn connect_repo(
    engine: &Engine,
    project: ProjectId,
    name: &str,
) -> Result<(RepoId, String, Op), String> {
    may_connect(engine, project)?;
    let name = repo_name(name).ok_or("Type it as owner/name, such as acme/website.")?;
    let model = engine.model();
    let mut repos = model.repos(project).into_iter();
    if repos.any(|repo| repo.full_name.eq_ignore_ascii_case(name)) {
        return Err(format!("{name} is connected already."));
    }
    let secret = client::random_secret()
        .map_err(|_| "Loomis could not make a secret for the webhook. Try again.")?;
    let id = RepoId::from_uuid(Uuid::now_v7());
    let op = Op::ConnectRepo {
        id,
        project,
        full_name: name.to_owned(),
        secret: Secret::new(secret.clone()),
    };
    Ok((id, secret, op))
}

/// The write that disconnects `id`, and the repository's name.
pub(crate) fn disconnect_repo(engine: &Engine, id: RepoId) -> Result<(String, Op), String> {
    let (project, name) = {
        let model = engine.model();
        let row = live(&model, id).ok_or(GONE)?;
        (row.project, row.full_name.clone())
    };
    may_connect(engine, project)?;
    Ok((name, Op::ArchiveRepo { id, archived: true }))
}

fn live(model: &Model, id: RepoId) -> Option<&RepoRow> {
    model.repo(id).filter(|repo| !repo.archived)
}
