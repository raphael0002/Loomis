//! What a person does on GitHub from here, with their own sign-in there.
use std::{mem, sync::Arc};

use client::{AuthError, Connection, Device, GitHub, GitHubError, TokenStore, local_address};
use domain::{GitLinkId, IssueId, ProjectId, RepoId};
use protocol::{GitKind, Provider};
use serde_json::Value;
use tokio::task::AbortHandle;

use super::{Answer, CANCELED, DONE, Desk, Mail, SIGN_IN, done, extras::Rest};
use crate::{
    message::{GitFound, GitHubCall, GitHubChoice, GitHubCode},
    writes::{
        branch_in, connect_repo, disconnect_repo, found_at, link_git, may_connect, task_repos,
        unlink_git,
    },
};

const CONNECT_FIRST: &str = "Connect GitHub first.";
const LINKED: &str = "That is linked already.";
const LEFT: &str = "You left that workspace before GitHub answered.";
const NOT_REACHED: &str = "GitHub cannot reach this Loomis server, because it runs on one \
    computer only. Put the server on a public address, then connect repositories.";

/// This phone and GitHub.
#[derive(Default)]
pub(super) struct Hub {
    /// Another place to ask than github.com.
    pub(super) api: Option<Arc<GitHub>>,
    /// The code a person has to enter, and for which app it is.
    code: Option<(String, Device)>,
    /// The call waiting for that.
    waiting: Option<(i64, AbortHandle)>,
    /// Webhooks to add once the server has answered for their repositories.
    hooks: Vec<(i64, Hook)>,
    /// The ones GitHub did not take, for another try.
    missed: Vec<Hook>,
}

/// What a connected repository still needs on GitHub.
struct Hook {
    repo: RepoId,
    name: String,
    url: String,
    secret: String,
}

impl Hub {
    fn api(&self) -> Result<Arc<GitHub>, String> {
        self.api.clone().map_or_else(
            || GitHub::new().map(Arc::new).map_err(|e| e.to_string()),
            Ok,
        )
    }
}

impl Desk {
    /// `None` when the answer comes later.
    pub(super) fn github(&mut self, id: i64, call: GitHubCall) -> Option<Answer> {
        match call {
            GitHubCall::GitHubAccount => return Some(done(self.github_token().is_some())),
            GitHubCall::GitHubSignIn => self.github_code(id),
            GitHubCall::GitHubWait => self.github_wait(id),
            GitHubCall::GitHubStop => {
                self.github_stop();
                return Some(Ok(DONE));
            }
            GitHubCall::GitHubSignOut => {
                return Some(if self.forget_github() {
                    Ok(DONE)
                } else {
                    Err("Loomis could not remove the GitHub sign-in from this phone.".into())
                });
            }
            GitHubCall::GitHubRepos { project } => self.github_repos(id, project),
            GitHubCall::ConnectRepo { project, name } => self.connect_repo(id, project, &name),
            GitHubCall::DisconnectRepo { id: repo } => return self.disconnect_repo(id, repo),
            GitHubCall::FindGit { task } => self.find_git(id, task),
            GitHubCall::LinkGit { task, found } => return Some(self.link_git(task, &found)),
            GitHubCall::LinkAddress { task, address } => {
                return self.link_address(id, task, &address);
            }
            GitHubCall::MakeBranch { task, repo } => self.make_branch(id, task, repo),
            GitHubCall::UnlinkGit { task, id } => return Some(self.unlink_git(task, id)),
        }
        .err()
        .map(Err)
    }

    /// Where this person's sign-in to GitHub is kept, one for each Loomis server.
    fn github_tokens(&self) -> Option<TokenStore> {
        let server = &self.account.as_ref()?.site.server;
        TokenStore::new(&self.store, &format!("github@{server}")).ok()
    }

    fn github_token(&self) -> Option<String> {
        self.github_tokens()?.load().ok().flatten()
    }

    /// Whether nothing of the sign-in is left on this phone.
    pub(super) fn forget_github(&mut self) -> bool {
        self.github_stop();
        self.github_tokens()
            .is_none_or(|tokens| tokens.clear().is_ok())
    }

    fn github_stop(&mut self) {
        self.hub.code = None;
        if let Some((waiting, task)) = self.hub.waiting.take() {
            task.abort();
            self.answer(waiting, Err(CANCELED.into()));
        }
    }

    /// Asks GitHub as this person and hands what it says to `then`, unless they have gone to
    /// another workspace since.
    fn ask_github<T, A>(
        &self,
        id: i64,
        ask: impl FnOnce(Arc<GitHub>, String) -> A,
        then: impl FnOnce(&mut Self, Result<T, GitHubError>) -> Answer + Send + 'static,
    ) -> Result<(), String>
    where
        T: Send + 'static,
        A: Future<Output = Result<T, GitHubError>> + Send + 'static,
    {
        let workspace = self.live.as_ref().ok_or(SIGN_IN)?.last.workspace;
        let token = self.github_token().ok_or(CONNECT_FIRST)?;
        let asked = ask(self.hub.api()?, token);
        let mail = self.mail.clone();
        self.runtime.spawn(async move {
            let said = asked.await;
            let rest: Rest = Box::new(move |desk| {
                let here = desk.live.as_ref().map(|live| live.last.workspace);
                if here != Some(workspace) {
                    return Err(LEFT.into());
                }
                // Taken back on GitHub: the next try starts with signing in.
                if matches!(said, Err(GitHubError::SignedOut)) {
                    desk.forget_github();
                }
                then(desk, said)
            });
            let _ = mail.send(Mail::Rest(id, rest));
        });
        Ok(())
    }

    fn github_code(&mut self, id: i64) -> Result<(), String> {
        self.github_stop();
        let site = Arc::clone(&self.account.as_ref().ok_or(SIGN_IN)?.site);
        let (api, mail) = (self.hub.api()?, self.mail.clone());
        self.runtime.spawn(async move {
            let started = async {
                let client_id = site
                    .auth
                    .client_id(Provider::GitHub)
                    .await
                    .map_err(|error| match error {
                        AuthError::Http(_) => "Loomis could not reach its server. Check your connection and try again.",
                        _ => "This Loomis server has no GitHub app set up. Its admin can add one.",
                    })?;
                let device = api.start(&client_id).await.map_err(|e| e.to_string())?;
                Ok::<_, String>((client_id, device))
            };
            let started = started.await;
            let rest: Rest = Box::new(move |desk| {
                let (client_id, device) = started?;
                let code = GitHubCode {
                    code: device.user_code.clone(),
                    page: device.verification_uri.clone(),
                };
                desk.hub.code = Some((client_id, device));
                done(code)
            });
            let _ = mail.send(Mail::Rest(id, rest));
        });
        Ok(())
    }

    fn github_wait(&mut self, id: i64) -> Result<(), String> {
        let (client_id, device) = self.hub.code.take().ok_or(CONNECT_FIRST)?;
        let (api, mail) = (self.hub.api()?, self.mail.clone());
        let waited = self.runtime.spawn(async move {
            let token = api.wait(&client_id, &device).await;
            let rest: Rest = Box::new(move |desk| {
                // Given up on, and answered, while this was on its way.
                desk.hub
                    .waiting
                    .take_if(|(waiting, _)| *waiting == id)
                    .ok_or(CANCELED)?;
                let token = token.map_err(|e| e.to_string())?;
                let tokens = desk.github_tokens().ok_or(SIGN_IN)?;
                tokens
                    .save(&token)
                    .map_err(|_| "Loomis could not keep the GitHub sign-in on this phone.")?;
                Ok(DONE)
            });
            let _ = mail.send(Mail::Rest(id, rest));
        });
        self.hub.waiting = Some((id, waited.abort_handle()));
        Ok(())
    }

    fn github_repos(&self, id: i64, project: ProjectId) -> Result<(), String> {
        may_connect(&self.live.as_ref().ok_or(SIGN_IN)?.engine, project)?;
        self.ask_github(
            id,
            |api, token| async move { api.repos(&token).await },
            move |desk, repos| {
                let live = desk.live.as_ref().ok_or(SIGN_IN)?;
                let model = live.engine.model();
                let here = model.repos(project);
                let choice = |repo: client::GitHubRepo| GitHubChoice {
                    connected: here
                        .iter()
                        .filter(|had| desk.hub.missed.iter().all(|hook| hook.repo != had.id))
                        .any(|had| had.full_name.eq_ignore_ascii_case(&repo.full_name)),
                    admin: repo.admin(),
                    private: repo.private,
                    about: repo.description,
                    name: repo.full_name,
                };
                let repos = repos.map_err(|e| e.to_string())?.into_iter();
                done(repos.map(choice).collect::<Vec<_>>())
            },
        )
    }

    /// The webhook is added once the server has the repository, so GitHub never sends to an
    /// address that the server does not know. Asked again for one without its webhook, only that
    /// is added.
    fn connect_repo(&mut self, id: i64, project: ProjectId, name: &str) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        may_connect(engine, project)?;
        let had = {
            let model = engine.model();
            let mut repos = model.repos(project).into_iter();
            let had = repos.find(|repo| repo.full_name.eq_ignore_ascii_case(name));
            had.map(|repo| repo.id)
        };
        if let Some(at) = self
            .hub
            .missed
            .iter()
            .position(|hook| Some(hook.repo) == had)
        {
            let hook = self.hub.missed.swap_remove(at);
            return self.add_hook(id, hook);
        }
        let (repo, secret, op) = connect_repo(engine, project, name)?;
        if engine.watch().borrow().connection != Connection::Online {
            return Err("You\u{2019}re offline. Try again when you are connected.".into());
        }
        let url = engine.hook_url(repo);
        if local_address(&url) {
            return Err(NOT_REACHED.into());
        }
        if self.github_token().is_none() {
            return Err(CONNECT_FIRST.into());
        }
        self.mutate(vec![op])?;
        let hook = Hook {
            repo,
            name: name.to_owned(),
            url,
            secret,
        };
        self.hub.hooks.push((id, hook));
        Ok(())
    }

    /// Adds the webhooks whose repositories the server has answered for by now. One it refused,
    /// or that was disconnected since, gets none.
    pub(super) fn run_hooks(&mut self) {
        let Some(live) = &self.live else {
            return;
        };
        let ready: Vec<_> = {
            let model = live.engine.model();
            let settled = |(_, hook): &mut (i64, Hook)| model.repo_settled(hook.repo);
            let ready = self.hub.hooks.extract_if(.., settled);
            ready
                .map(|(id, hook)| {
                    let here = model.repo(hook.repo).is_some_and(|repo| !repo.archived);
                    (id, hook, here)
                })
                .collect()
        };
        for (id, hook, here) in ready {
            let asked = if here {
                self.add_hook(id, hook)
            } else {
                Err(format!(
                    "The server did not connect {}. Nothing was added on GitHub.",
                    hook.name
                ))
            };
            if let Err(error) = asked {
                self.answer(id, Err(error));
            }
        }
    }

    fn add_hook(&mut self, id: i64, hook: Hook) -> Result<(), String> {
        let (name, url, secret) = (hook.name.clone(), hook.url.clone(), hook.secret.clone());
        let missing = |hook: &Hook, why: &str| {
            format!(
                "{} is connected, but its webhook on GitHub is missing. {why} Choose it again to \
                 add the webhook.",
                hook.name
            )
        };
        if self.github_token().is_none() {
            let said = missing(&hook, CONNECT_FIRST);
            self.hub.missed.push(hook);
            return Err(said);
        }
        self.ask_github(
            id,
            move |api, token| async move { api.add_hook(&token, &name, &url, &secret).await },
            move |desk, added| {
                added.map_err(|error| {
                    let said = missing(&hook, &error.to_string());
                    desk.hub.missed.push(hook);
                    said
                })?;
                Ok(DONE)
            },
        )
    }

    /// Another workspace opens, or none: what still waits here gets no webhook.
    pub(super) fn leave_hooks(&mut self) {
        self.hub.missed.clear();
        for (id, hook) in mem::take(&mut self.hub.hooks) {
            let said = format!(
                "You left before {} got its webhook on GitHub. If it is connected there, \
                 disconnect it and connect it again.",
                hook.name
            );
            self.answer(id, Err(said));
        }
    }

    /// Nothing is taken from it from now on, whatever becomes of its webhook.
    fn disconnect_repo(&self, id: i64, repo: RepoId) -> Option<Answer> {
        let disconnected = || {
            let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
            let (name, op) = disconnect_repo(engine, repo)?;
            self.mutate(vec![op])?;
            Ok::<_, String>(name)
        };
        let name = match disconnected() {
            Ok(name) => name,
            Err(error) => return Some(Err(error)),
        };
        let left = format!(
            "The webhook of {name} is still on GitHub. You can delete it in the repository\u{2019}s \
             settings there."
        );
        let (full, still) = (name, left.clone());
        let asked = self.ask_github(
            id,
            move |api, token| async move {
                let path = format!("/github/{repo}");
                api.set_hook(&token, &full, &path, false).await
            },
            move |_, switched| done(switched.err().map(|_| still)),
        );
        asked.err().map(|_| done(left))
    }

    fn find_git(&self, id: i64, task: IssueId) -> Result<(), String> {
        let repos = task_repos(&self.live.as_ref().ok_or(SIGN_IN)?.engine, task)?;
        self.ask_github(
            id,
            |api, token| async move {
                let mut found = Vec::new();
                for (id, name) in repos {
                    let pulls = api.pulls(&token, &name).await?;
                    found.extend(pulls.into_iter().map(|pull| GitFound::pull(id, pull)));
                    let branches = api.branches(&token, &name).await?;
                    found.extend(branches.into_iter().map(|name| GitFound::branch(id, name)));
                }
                Ok(found)
            },
            |_, found| done(found.map_err(|e| e.to_string())?),
        )
    }

    fn link_git(&mut self, task: IssueId, found: &GitFound) -> Answer {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let op = link_git(engine, task, found)?.ok_or(LINKED)?;
        self.edit(vec![op])
    }

    fn unlink_git(&mut self, task: IssueId, link: GitLinkId) -> Answer {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let op = unlink_git(engine, task, link)?;
        self.edit(vec![op])
    }

    fn link_address(&mut self, id: i64, task: IssueId, address: &str) -> Option<Answer> {
        let found = self.live.as_ref().ok_or_else(|| SIGN_IN.to_owned());
        let (found, name) = match found.and_then(|live| found_at(&live.engine, task, address)) {
            Ok(found) => found,
            Err(error) => return Some(Err(error)),
        };
        let number = found.external.parse().ok();
        let number = number.filter(|_| found.kind == GitKind::Pull);
        let (repo, plain) = (found.repo, found.clone());
        let asked = number.map(|number| {
            self.ask_github(
                id,
                move |api, token| async move { api.pull(&token, &name, number).await },
                move |desk, pull| {
                    // Its number is enough: what GitHub sends next brings the title.
                    let found = pull.map_or(plain, |pull| GitFound::pull(repo, pull));
                    desk.link_git(task, &found)
                },
            )
        });
        match asked {
            Some(Ok(())) => None,
            _ => Some(self.link_git(task, &found)),
        }
    }

    fn make_branch(&self, id: i64, task: IssueId, repo: RepoId) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let (name, full) = branch_in(engine, task, repo)?;
        let branch = name.clone();
        self.ask_github(
            id,
            move |api, token| async move { api.make_branch(&token, &full, &branch).await },
            move |desk, made| {
                made.map_err(|e| e.to_string())?;
                let engine = &desk.live.as_ref().ok_or(SIGN_IN)?.engine;
                // Nothing to link when GitHub told the server first.
                let op = link_git(engine, task, &GitFound::branch(repo, name.clone()))?;
                desk.mutate(op.into_iter().collect())?;
                Ok(super::Done {
                    value: Value::String(name),
                    undo: false,
                })
            },
        )
    }
}
