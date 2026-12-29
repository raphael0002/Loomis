//! The documents of a project: files that are put among them, and what is asked of the server.
use client::{Asked, AuthError, Connection};
use domain::{AttachmentId, FileKind, ProjectId, UserId, attachment_name, file_words};
use protocol::{FileSearch, Op};

use super::{Answer, DONE, Desk, Done, Mail, SIGN_IN, done};
use crate::{
    message::{Call, FoundFiles, Thing},
    parcels::{Parcel, To},
    screens::{View, passes},
    writes::{UNEXPECTED, clash, erase, may_upload, ops},
};

/// How many files with the searched words show on the page of a project's documents, and under
/// everything else that a search found.
const FOUND: usize = 12;
const FOUND_ANYWHERE: usize = 8;

/// An answer that names what the rows know, so it is put into words on this thread.
pub(super) type Worded = Box<dyn FnOnce(&View) -> Answer + Send>;

impl Desk {
    /// `None` when the answer comes later.
    pub(super) fn of_documents(&mut self, id: i64, call: Call) -> Option<Answer> {
        match call {
            Call::ShowDocuments { project, looking } => {
                let Some(live) = &mut self.live else {
                    return Some(Err(SIGN_IN.into()));
                };
                live.lookings.insert(project, looking);
                Some(Ok(DONE))
            }
            Call::PlacesFor { things } => Some(self.word(|view| done(view.places_for(&things)))),
            call @ Call::MakeFolder { .. } => Some(self.make_folder(call)),
            Call::EraseDocuments { things } => Some(self.erase(things)),
            call @ Call::AddDocument { .. } => self.add_document(id, call).transpose(),
            Call::SearchFiles {
                query,
                project,
                kind,
                person,
            } => self
                .search_files(id, query, project, (kind, person))
                .transpose(),
            _ => Some(Err(UNEXPECTED.into())),
        }
    }

    pub(super) fn word(&self, answer: impl FnOnce(&View) -> Answer) -> Answer {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        answer(&View::new(&live.engine.model()))
    }

    /// Answers a call once the server has, with what the rows say then.
    pub(super) fn await_worded<T: Send + 'static>(
        &self,
        id: i64,
        asked: Asked<T>,
        answer: impl FnOnce(Result<T, AuthError>, &View) -> Answer + Send + 'static,
    ) {
        let mail = self.mail.clone();
        self.runtime.spawn(async move {
            let got = asked.await.unwrap_or(Err(AuthError::Timeout));
            let _ = mail.send(Mail::Worded(id, Box::new(|view| answer(got, view))));
        });
    }

    fn make_folder(&mut self, call: Call) -> Answer {
        let ops = ops(&self.live.as_ref().ok_or(SIGN_IN)?.engine, call)?;
        let made = ops.iter().find_map(|op| match op {
            Op::CreateFolder { id, .. } => Some(*id),
            _ => None,
        });
        let Done { undo, .. } = self.edit(ops)?;
        Ok(Done {
            undo,
            ..done(made)?
        })
    }

    fn erase(&self, things: Vec<Thing>) -> Answer {
        let ops = erase(&self.live.as_ref().ok_or(SIGN_IN)?.engine, things)?;
        self.mutate(ops)?;
        Ok(DONE)
    }

    fn add_document(&self, id: i64, call: Call) -> Result<Option<Done>, String> {
        let Call::AddDocument {
            project,
            folder,
            name,
            path,
            same,
        } = call
        else {
            return Err(UNEXPECTED.into());
        };
        let to = |replaces| To::Document {
            project,
            folder,
            replaces,
        };
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        may_upload(&live.engine, &to(None))?;
        let coming = live.parcels.names_into(project, folder);
        let name = attachment_name(&name);
        let place = (project, folder);
        let clash = clash(&live.engine.model(), place, name, same, &coming);
        match clash {
            Err(taken) => done(taken).map(Some),
            Ok((name, replaces)) => {
                self.check_file(id, Parcel::new(to(replaces), name), path.into())?;
                Ok(None)
            }
        }
    }

    fn search_files(
        &self,
        id: i64,
        text: String,
        project: Option<ProjectId>,
        (kind, person): (Option<FileKind>, Option<UserId>),
    ) -> Result<Option<Done>, String> {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        let online = live.engine.watch().borrow().connection == Connection::Online;
        if !online || file_words(&text).is_none() {
            return done(FoundFiles::default()).map(Some);
        }
        let most = if project.is_some() {
            FOUND
        } else {
            FOUND_ANYWHERE
        };
        let search = FileSearch {
            text,
            project,
            file: None,
        };
        let asked = live.engine.ask(async move |auth, token, workspace| {
            auth.file_search(&token, workspace, &search).await
        });
        self.await_worded(id, asked, move |got, view| {
            // Names are found all the same when the server cannot look inside.
            let Ok(got) = got else {
                return done(FoundFiles::default());
            };
            let hits = got.hits.into_iter();
            let mut hits: Vec<_> = hits.filter(|hit| passes(&hit.file, kind, person)).collect();
            let more = got.more || hits.len() > most;
            hits.truncate(most);
            let hits = hits.into_iter().map(|hit| view.found_file(hit)).collect();
            done(FoundFiles { hits, more })
        });
        Ok(None)
    }

    /// Moves to the trash the files whose place another was to take that is there now.
    pub(super) fn replace_old(&self) {
        let Some(live) = &self.live else {
            return;
        };
        let ops: Vec<_> = {
            let model = live.engine.model();
            let old = live.parcels.replaced().filter(|(new, old)| {
                model.attachment(AttachmentId::from_uuid(*new)).is_some()
                    && model.attachment(*old).is_some_and(|old| !old.archived)
            });
            old.map(|(_, id)| Op::ArchiveAttachment { id, archived: true })
                .collect()
        };
        if let Err(why) = self.mutate(ops) {
            self.notice(&why);
        }
    }
}
