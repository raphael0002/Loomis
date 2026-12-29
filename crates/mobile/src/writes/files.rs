//! What is done to the files of a task, and whether one may go somewhere.
use client::{Engine, Model};
use domain::{Action, AttachmentId, IssueId, MessageId, can_post, file_rename};
use protocol::{AttachmentRow, Op};

use super::{GONE, NOT_ALLOWED, UNEXPECTED, chat, documents::may_add, permit};
use crate::{
    message::Call,
    parcels::{Parcel, To},
    screens::View,
};

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    Ok(vec![match call {
        Call::RenameFile { id, name } => {
            let row = change(model, view, id)?;
            let name = file_rename(&row.name, &name)
                .map_err(|_| "Not a name a file can have here. Programs are refused.")?;
            if name == row.name {
                return Ok(Vec::new());
            }
            Op::RenameAttachment { id, name }
        }
        Call::TrashFile { id, on } => {
            change(model, view, id)?;
            Op::ArchiveAttachment { id, archived: on }
        }
        _ => return Err(UNEXPECTED.into()),
    }])
}

pub(super) fn change<'a>(
    model: &'a Model,
    view: &View,
    id: AttachmentId,
) -> Result<&'a AttachmentRow, &'static str> {
    let row = model.attachment(id).ok_or(GONE)?;
    if view.may_change(row) {
        Ok(row)
    } else {
        Err(NOT_ALLOWED)
    }
}

/// Whether this person may put a file there.
pub(crate) fn may_upload(engine: &Engine, to: &To) -> Result<(), &'static str> {
    let model = engine.model();
    match *to {
        To::Chat { channel, .. } => chat::open_room(&model, channel, can_post),
        To::Task { task } => writes_on(&model, task),
        To::Document {
            project, folder, ..
        } => may_add(&model, project, folder),
    }
}

fn writes_on(model: &Model, task: IssueId) -> Result<(), &'static str> {
    permit(model, &View::new(model), task, Action::Comment).map(|_| ())
}

/// The message that carries a file which was uploaded, under the ids it was given when it was chosen.
pub(crate) fn file_message(engine: &Engine, parcel: &Parcel) -> Result<Vec<Op>, String> {
    let To::Chat {
        channel,
        thread,
        reply_to,
        quiet,
    } = parcel.to
    else {
        return Err(UNEXPECTED.into());
    };
    let model = engine.model();
    let mut op = chat::post(
        &model,
        &View::new(&model),
        Call::SendMessage {
            channel,
            thread,
            text: String::new(),
            mentions: Vec::new(),
            files: vec![AttachmentId::from_uuid(parcel.id)],
            task: None,
            reply_to,
            quiet,
            shout: None,
        },
    )?;
    if let Op::PostMessage { id, .. } = &mut op {
        *id = MessageId::from_uuid(parcel.id);
    }
    if let (
        Some(voice),
        Op::PostMessage {
            id,
            channel,
            thread,
            reply_to,
            quiet,
            ..
        },
    ) = (&parcel.voice, &op)
    {
        op = Op::PostVoice {
            id: *id,
            channel: *channel,
            thread: *thread,
            file: AttachmentId::from_uuid(parcel.id),
            voice: voice.clone(),
            reply_to: *reply_to,
            quiet: *quiet,
        };
    }
    Ok(vec![op])
}
