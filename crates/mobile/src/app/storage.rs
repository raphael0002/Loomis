//! What a workspace keeps, asked of the server by its owners and admins.
use client::AuthError;
use domain::FileRules;
use protocol::FileListing;

use super::{Answer, DONE, Desk, NO_ANSWER, SIGN_IN, done};
use crate::{message::Call, screens::storage_rules, writes::UNEXPECTED};

impl Desk {
    /// `None` when the answer comes later.
    pub(super) fn of_storage(&self, id: i64, call: Call) -> Option<Answer> {
        let asked = match call {
            Call::Storage => self.totals(id),
            Call::ListFiles { listing } => self.list_files(id, listing),
            Call::StorageRules => self.file_rules(id),
            Call::SetStorageRules { rules } => self.set_file_rules(id, rules),
            Call::EmptyFileTrash => self.empty_file_trash(id),
            _ => Err(UNEXPECTED),
        };
        asked.err().map(|why| Err(why.into()))
    }

    fn totals(&self, id: i64) -> Result<(), &'static str> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine
            .ask(async move |auth, token, workspace| auth.file_totals(&token, workspace).await);
        self.await_worded(id, asked, |got, view| match got {
            Ok(totals) => done(view.storage(&totals)),
            Err(error) => Err(failed("The files were not added up", &error)),
        });
        Ok(())
    }

    fn list_files(&self, id: i64, listing: FileListing) -> Result<(), &'static str> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, workspace| {
            auth.file_list(&token, workspace, &listing).await
        });
        self.await_worded(id, asked, |got, view| match got {
            Ok(listed) => done(view.stored_files(listed)),
            Err(error) => Err(failed("The files did not load", &error)),
        });
        Ok(())
    }

    fn file_rules(&self, id: i64) -> Result<(), &'static str> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine
            .ask(async move |auth, token, workspace| auth.file_settings(&token, workspace).await);
        self.await_answer(id, asked, |got| match got {
            Ok(settings) => done(storage_rules(&settings)),
            Err(error) => Err(failed("The settings for files did not load", &error)),
        });
        Ok(())
    }

    fn set_file_rules(&self, id: i64, rules: FileRules) -> Result<(), &'static str> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        rules.check().map_err(|_| UNEXPECTED)?;
        let asked = engine.ask(async move |auth, token, workspace| {
            auth.change_file_rules(&token, workspace, &rules).await
        });
        self.await_answer(id, asked, |got| match got {
            Ok(()) => Ok(DONE),
            Err(error) => Err(failed("The settings for files were not saved", &error)),
        });
        Ok(())
    }

    fn empty_file_trash(&self, id: i64) -> Result<(), &'static str> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, workspace| {
            auth.empty_file_trash(&token, workspace).await
        });
        self.await_answer(id, asked, |got| match got {
            Ok(erased) => done(erased),
            Err(error) => Err(failed("The trash was not emptied", &error)),
        });
        Ok(())
    }
}

fn failed(what: &str, error: &AuthError) -> String {
    let why = match error {
        AuthError::Server(401) => "your sign-in had to be renewed. Try again",
        AuthError::Server(403) => "only owners and admins may do that",
        AuthError::Server(404) => "this server is older than the app and needs an update",
        AuthError::Server(_) => "the server could not do it",
        _ => NO_ANSWER,
    };
    format!("{what}: {why}.")
}
