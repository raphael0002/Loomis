//! Getting into a workspace that asks for more: this person's second step, and signing in again.
use std::sync::Arc;

use client::{Asked, AuthError};
use protocol::Secret;

use super::{Answer, DONE, Desk, Mail, SIGN_IN, done, extras::Rest, kept, setup::failed};

impl Desk {
    pub(super) fn second_step(&self, id: i64) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, _| auth.second_step(&token).await);
        self.await_answer(id, asked, |got| match got {
            Ok(step) => done(step),
            // An older server has none.
            Err(AuthError::Server(404 | 405)) => done(serde_json::json!({
                "known": false, "offered": false, "on": false, "passed": false, "spare": 0,
            })),
            Err(error) => Err(failed("Your second step did not load", &error)),
        });
        Ok(())
    }

    pub(super) fn begin_second_step(&self, id: i64) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, _| auth.begin_second_step(&token).await);
        self.await_answer(id, asked, |got| match got {
            Ok(secret) => done(secret),
            Err(error) => Err(not_passed("Your second step was not set up", &error)),
        });
        Ok(())
    }

    pub(super) fn pass_second_step(&self, id: i64, code: Secret) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine
            .ask(async move |auth, token, _| auth.pass_second_step(&token, code.expose()).await);
        self.with_code(id, asked);
        Ok(())
    }

    pub(super) fn end_second_step(&self, id: i64, code: Secret) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine
            .ask(async move |auth, token, _| auth.end_second_step(&token, code.expose()).await);
        self.with_code(id, asked);
        Ok(())
    }

    /// Answers with what a right code brought, and looks which workspaces open now.
    fn with_code<T: serde::Serialize + Send + 'static>(&self, id: i64, asked: Asked<T>) {
        let mail = self.mail.clone();
        self.runtime.spawn(async move {
            let got = asked.await.unwrap_or(Err(AuthError::Timeout));
            let rest: Rest = Box::new(move |desk| {
                let brought =
                    got.map_err(|error| not_passed("The code was not checked", &error))?;
                if let Some(live) = &desk.live {
                    live.engine.retry();
                }
                desk.load_workspaces(None);
                done(brought)
            });
            let _ = mail.send(Mail::Rest(id, rest));
        });
    }

    /// Ends the sign-in as if the server had, so what was not sent stays, and the next one opens
    /// this workspace.
    pub(super) fn sign_in_again(&mut self) -> Answer {
        let (live, account) = (self.live.as_ref())
            .zip(self.account.as_ref())
            .ok_or(SIGN_IN)?;
        let name = &live.last.workspace_name;
        let reason = format!("Sign in again to open {name}.{}", kept(live.waiting()));
        let (site, access) = (Arc::clone(&account.site), account.access.clone());
        self.close(Some(reason));
        self.revoke(site, access);
        Ok(DONE)
    }
}

/// Why the server did not take a code, or gives no new secret.
pub(super) fn not_passed(what: &str, error: &AuthError) -> String {
    match error {
        AuthError::Server(400) => "Your second step is on already.".into(),
        AuthError::Server(403) => {
            "That code is not right, or it was used before. Type the newest one.".into()
        }
        AuthError::Server(429) => "Too many wrong codes. Wait a while, or use a spare code.".into(),
        AuthError::Server(503) => {
            "This server cannot keep a second step. Ask the person who runs it.".into()
        }
        other => failed(what, other),
    }
}
