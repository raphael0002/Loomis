//! The settings, and what of them only the server knows: other devices, the audit log and new
//! workspaces.
use client::{AuthError, time_zones};
use protocol::{AuditKind, AuditQuery, MyWorkspace, SessionRow};
use uuid::Uuid;

use super::{Answer, DONE, Desk, Mail, NO_ANSWER, SIGN_IN, choice, done, extras::Rest};
use crate::{
    message::{Setup, SignedInOn},
    writes::{checked_name, setup_ops},
};

impl Desk {
    /// `None` when the answer comes later.
    pub(super) fn of_setup(&mut self, id: i64, call: Setup) -> Option<Answer> {
        let asked = match call {
            Setup::TimeZones => return Some(done(time_zones())),
            Setup::Devices => self.devices(id),
            Setup::EndDevice { id: device } => self.end_device(id, device),
            Setup::Audit { kind, text, before } => self.audit(id, kind, &text, before),
            Setup::MakeWorkspace { name } => self.make_workspace(id, &name),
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

    fn audit(
        &self,
        id: i64,
        kind: Option<AuditKind>,
        text: &str,
        before: Option<Uuid>,
    ) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let text = text.trim();
        let query = AuditQuery {
            kind,
            q: (!text.is_empty()).then(|| text.to_owned()),
            before,
        };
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

fn failed(what: &str, error: &AuthError) -> String {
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
