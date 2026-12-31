//! The settings, and what of them only the server knows: other devices, the audit log and new
//! workspaces.
use std::path::Path;

use client::{
    AuthError, import_outcome, import_problem, import_refusal, read_export_file, rows_left_out,
    time_zones,
};
use domain::{ImportFormat, ProjectId, import_format, landing_state, read_export};
use protocol::{AuditQuery, MyWorkspace, SessionRow};
use uuid::Uuid;

use super::{Answer, DONE, Desk, Mail, NO_ANSWER, SIGN_IN, choice, done, extras::Rest};
use crate::{
    message::{ImportLands, ImportSeen, Setup, SignedInOn},
    writes::{checked_name, setup_ops},
};

/// How many tasks of an export are named before it is imported.
const LISTED: usize = 4;

impl Desk {
    /// `None` when the answer comes later.
    pub(super) fn of_setup(&mut self, id: i64, call: Setup) -> Option<Answer> {
        let asked = match call {
            Setup::TimeZones => return Some(done(time_zones())),
            Setup::Devices => self.devices(id),
            Setup::EndDevice { id: device } => self.end_device(id, device),
            Setup::Audit {
                kind,
                text,
                before,
                person,
                ip,
                from_ms,
                until_ms,
            } => {
                let text = text.trim();
                let query = AuditQuery {
                    kind,
                    q: (!text.is_empty()).then(|| text.to_owned()),
                    before,
                    person,
                    from_ms,
                    until_ms,
                    ip,
                    ..AuditQuery::default()
                };
                self.audit(id, query)
            }
            Setup::MakeWorkspace { name } => self.make_workspace(id, &name),
            Setup::ReadImport {
                project,
                path,
                format,
            } => return Some(self.read_import(project, &path, format.as_deref())),
            Setup::Import {
                project,
                path,
                format,
            } => self.import(id, project, &path, &format),
            Setup::SecondStep => self.second_step(id),
            Setup::BeginSecondStep => self.begin_second_step(id),
            Setup::PassSecondStep { code } => self.pass_second_step(id, code),
            Setup::EndSecondStep { code } => self.end_second_step(id, code),
            Setup::SignInAgain => return Some(self.sign_in_again()),
            other => return Some(self.set_up(other)),
        };
        asked.err().map(Err)
    }

    fn set_up(&mut self, call: Setup) -> Answer {
        // The amounts stay as they are, so taking it back later could mean something else.
        let stands = matches!(call, Setup::SetCurrency { .. });
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        let ops = setup_ops(&live.engine.model(), call)?;
        if stands {
            self.mutate(ops)?;
            return Ok(DONE);
        }
        self.edit(ops)
    }

    fn read_import(&self, project: ProjectId, path: &str, format: Option<&str>) -> Answer {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        let text = read_export_file(Path::new(path))?;
        let format = (format.and_then(ImportFormat::named))
            .or_else(|| import_format(&text).ok())
            .unwrap_or(ImportFormat::Csv);
        let read = read_export(format, &text);
        let problem = import_problem(format, &read);
        let export = read.unwrap_or_default();
        let model = live.engine.model();
        let mut states: Vec<_> = (model.states())
            .filter(|state| state.project == project)
            .collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        let mut lands: Vec<_> = states
            .iter()
            .map(|to| ImportLands {
                name: to.name.clone(),
                tasks: 0,
            })
            .collect();
        for issue in &export.issues {
            let found = landing_state(&issue.status, &states, |to| Some(to.category));
            let at = found.and_then(|found| states.iter().position(|to| to.id == found.id));
            if let Some(at) = at {
                lands[at].tasks += 1;
            }
        }
        lands.retain(|to| to.tasks > 0);
        done(ImportSeen {
            format: format.name().to_owned(),
            tasks: export.issues.len(),
            first: (export.issues.iter().take(LISTED))
                .map(|issue| issue.title.clone())
                .collect(),
            lands,
            left_out: (!export.untitled.is_empty()).then(|| rows_left_out(&export.untitled)),
            problem,
        })
    }

    fn import(&self, id: i64, project: ProjectId, path: &str, format: &str) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let format = ImportFormat::named(format).ok_or("This kind of file is not known.")?;
        let text = read_export_file(Path::new(path))?;
        let name = (engine.model().project(project))
            .map_or_else(|| "the project".to_owned(), |row| row.name.clone());
        let asked = engine.ask(async move |auth, token, workspace| {
            auth.import_tasks(&token, workspace, project, (format, text))
                .await
        });
        self.await_answer(id, asked, move |got| match got {
            Ok(came) => done(import_outcome(came, &name)),
            Err(error) => Err(import_refusal(&error, &name)),
        });
        Ok(())
    }

    fn devices(&self, id: i64) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, _| auth.sessions(&token).await);
        self.await_answer(id, asked, |got| match got {
            Ok(rows) => done(rows.into_iter().map(signed_in_on).collect::<Vec<_>>()),
            Err(error) => Err(failed("Your devices did not load", &error)),
        });
        Ok(())
    }

    fn end_device(&self, id: i64, device: Uuid) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, _| auth.end_session(&token, device).await);
        self.await_answer(id, asked, |got| match got {
            Ok(()) => Ok(DONE),
            Err(error) => Err(failed("That device was not signed out", &error)),
        });
        Ok(())
    }

    fn audit(&self, id: i64, query: AuditQuery) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine
            .ask(async move |auth, token, workspace| auth.audit(&token, workspace, &query).await);
        self.await_worded(id, asked, |got, view| match got {
            Ok(page) => done(view.audit_log(page)),
            Err(error) => Err(failed("The audit log did not load", &error)),
        });
        Ok(())
    }

    /// Makes a workspace and goes to it, unless the person went elsewhere meanwhile.
    fn make_workspace(&self, id: i64, name: &str) -> Result<(), String> {
        let name = checked_name(name)?.to_owned();
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        let asked = (live.engine)
            .ask(async move |auth, token, _| auth.create_workspace(&token, &name, None).await);
        let (mail, from) = (self.mail.clone(), (self.round, live.last.workspace));
        self.runtime.spawn(async move {
            let got = asked.await.unwrap_or(Err(AuthError::Timeout));
            let rest: Rest = Box::new(move |desk| {
                let made = got.map_err(|error| not_made(&error))?;
                desk.go_to_new(&made, from)
            });
            let _ = mail.send(Mail::Rest(id, rest));
        });
        Ok(())
    }

    fn go_to_new(
        &mut self,
        made: &MyWorkspace,
        (round, from): (u64, domain::WorkspaceId),
    ) -> Answer {
        let there = self.live.as_ref().map(|live| live.last.workspace);
        let Some(account) = self.account.as_mut().filter(|_| round == self.round) else {
            return Ok(DONE);
        };
        if account.workspaces.iter().all(|space| space.id != made.id) {
            account.workspaces.push(choice(made));
        }
        self.load_workspaces(None);
        if there == Some(from) {
            self.switch(made.id)
        } else {
            Ok(DONE)
        }
    }
}

fn signed_in_on(row: SessionRow) -> SignedInOn {
    SignedInOn {
        id: row.id,
        device: row.device,
        last_used_ms: row.last_used_ms,
        here: row.current,
    }
}

pub(super) fn failed(what: &str, error: &AuthError) -> String {
    let why = match error {
        AuthError::Server(401) => "your sign-in had to be renewed. Try again",
        AuthError::Server(403) => "your role does not allow it",
        AuthError::Server(_) => "the server could not do it",
        _ => NO_ANSWER,
    };
    format!("{what}: {why}.")
}

fn not_made(error: &AuthError) -> String {
    match error {
        AuthError::Server(403) => {
            "You cannot create a workspace. Guests only visit, and one person can own at most 10."
                .into()
        }
        other => failed("The workspace was not made", other),
    }
}
