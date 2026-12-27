//! Messages, channels and what people do with them.
use std::collections::HashSet;

use client::{Engine, Model};
use domain::{
    Actor, CHANNEL_START_MAX, ChannelId, ChannelKind, FILES_PER_MESSAGE_MAX, IssueId, MENTIONS_MAX,
    MESSAGE_MAX, MessageId, ProjectId, READ_BATCH_MAX, Room, TITLE_MAX, UserId, can_add_to_channel,
    can_create_channel, can_delete_message, can_edit_message, can_mark_message, can_open_direct,
    can_post, channel_name, direct_channel, mention_handles, message_emoji, message_text,
};
use protocol::{MessageRow, Op};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED, new_task, sentence};
use crate::{
    mentions::{Named, to_handles},
    message::Call,
    screens::View,
};

/// The writes of a call about messages.
pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    let op = match call {
        Call::SendMessage {
            channel,
            thread,
            text,
            mentions,
            files,
            task,
        } => {
            open_room(model, channel, can_post)?;
            if files.len() > FILES_PER_MESSAGE_MAX {
                return Err(format!(
                    "A message can carry {FILES_PER_MESSAGE_MAX} files."
                ));
            }
            if task.is_some_and(|task| model.issue(task).is_none()) {
                return Err(GONE.into());
            }
            let carries = !files.is_empty() || task.is_some();
            let (text, mentions) = written(model, view, channel, &text, &mentions, None, carries)?;
            Op::PostMessage {
                id: MessageId::from_uuid(Uuid::now_v7()),
                channel,
                thread: thread.map(|id| root_of(model, channel, id)).transpose()?,
                text,
                mentions,
                files,
                card: task,
                share: None,
            }
        }
        Call::EditMessage { id, text, mentions } => {
            let row = message(model, id, |me, room, row| {
                can_edit_message(me, room, row.author)
            })?;
            let carries = !row.files.is_empty() || row.card.is_some() || row.shared.is_some();
            let (text, mentions) = written(
                model,
                view,
                row.channel,
                &text,
                &mentions,
                Some(row),
                carries,
            )?;
            Op::EditMessage { id, text, mentions }
        }
        Call::DeleteMessage { id } => {
            message(model, id, |me, room, row| {
                can_delete_message(me, room, row.author)
            })?;
            Op::DeleteMessage { id, deleted: true }
        }
        Call::ReactMessage { id, emoji, on } => {
            message(model, id, |me, room, _| can_post(me, room))?;
            let emoji = message_emoji(&emoji).ok_or("Loomis does not have that emoji.")?;
            Op::ReactToMessage {
                id,
                emoji: emoji.to_owned(),
                on,
            }
        }
        Call::DecideMessage { id, on } => {
            message(model, id, |me, room, _| can_mark_message(me, room))?;
            Op::DecideMessage { id, on }
        }
        Call::NotifyChat { channel, notify } => {
            open_room(model, channel, |_, room| room.member)?;
            Op::SetChannelNotify { channel, notify }
        }
        _ => return Err(UNEXPECTED.into()),
    };
    Ok(vec![op])
}

/// Checks `rule` in a channel that is not archived: such a one can only be read.
fn open_room(
    model: &Model,
    channel: ChannelId,
    rule: impl Fn(&Actor, Room) -> bool,
) -> Result<(), &'static str> {
    let row = model.channel(channel).ok_or(GONE)?;
    let room = model.room(channel).ok_or(GONE)?;
    let allowed = model.actor(None).is_some_and(|me| rule(&me, room));
    if allowed && !row.archived {
        Ok(())
    } else {
        Err(NOT_ALLOWED)
    }
}

/// The message `id`, when `rule` lets this person do something with it.
fn message(
    model: &Model,
    id: MessageId,
    rule: impl Fn(&Actor, Room, &MessageRow) -> bool,
) -> Result<&MessageRow, &'static str> {
    let row = model.message(id).filter(|row| !row.deleted).ok_or(GONE)?;
    open_room(model, row.channel, |me, room| rule(me, room, row))?;
    Ok(row)
}

/// The message that an answer to `id` goes under: an answer itself has none.
fn root_of(model: &Model, channel: ChannelId, id: MessageId) -> Result<MessageId, &'static str> {
    // One that is not here yet is the server's to check.
    let Some(row) = model.message(id) else {
        return Ok(id);
    };
    if row.channel == channel {
        Ok(row.thread.unwrap_or(id))
    } else {
        Err(GONE)
    }
}

/// `text` as a message keeps it, and whom it mentions. `mentions` says whom each first name means;
/// one it does not cover means whom it meant in `before`, the message that is edited.
fn written(
    model: &Model,
    view: &View,
    channel: ChannelId,
    text: &str,
    mentions: &[UserId],
    before: Option<&MessageRow>,
    carries: bool,
) -> Result<(String, Vec<UserId>), String> {
    let mut people: Vec<Named> = mentions.iter().filter_map(|id| view.named(*id)).collect();
    let given: HashSet<String> = people.iter().map(|one| one.name.clone()).collect();
    let earlier = before.map_or_else(Vec::new, |row| view.shown_text(&row.text, &row.mentions).1);
    let earlier = earlier.into_iter().filter_map(|id| view.named(id));
    people.extend(earlier.filter(|one| !given.contains(&one.name)));

    let (text, named) = to_handles(text, &people);
    let text = match message_text(&text, carries) {
        Ok(text) => text.to_owned(),
        Err(domain::DomainError::MessageTooLong) => {
            return Err(format!(
                "A message can have at most {MESSAGE_MAX} characters."
            ));
        }
        Err(error) => return Err(sentence(error)),
    };
    // A handle typed out counts too, for everyone who has it.
    let mut typed = mention_handles(&text);
    typed.retain(|handle| !named.iter().any(|one| one.handle.as_ref() == Some(handle)));
    let mut mentions = model.channel_readers(channel);
    mentions.retain(|user| {
        let handle = || view.named(*user).and_then(|one| one.handle);
        named.iter().any(|one| one.user == *user)
            || handle().is_some_and(|handle| typed.contains(&handle))
    });
    mentions.truncate(MENTIONS_MAX);
    Ok((text, mentions))
}

/// A task made of a message, with its card on the message.
pub(crate) fn task_from_message(
    engine: &Engine,
    id: MessageId,
    project: ProjectId,
) -> Result<(IssueId, Vec<Op>), String> {
    let model = engine.model();
    let view = View::new(&model);
    let row = message(&model, id, |me, room, _| can_mark_message(me, room))?;
    if row.card.is_some() {
        return Err("That message has a task already.".into());
    }
    let words = view.shown_text(&row.text, &row.mentions).0;
    let text = match &row.shared {
        Some(shared) if words.is_empty() => view.shown_text(&shared.text, &[]).0,
        _ => words,
    };
    let first = text.lines().map(str::trim).find(|line| !line.is_empty());
    let title = match (first, row.files.first()) {
        (Some(line), _) => line,
        (None, Some(file)) => &file.name,
        (None, None) => "",
    };
    let title: String = title.chars().take(TITLE_MAX).collect();
    let (task, op) = new_task(&view, project, &title, text, None)?;
    let card = Op::SetMessageCard {
        id,
        card: Some(task),
    };
    Ok((task, vec![op, card]))
}

/// The direct channel with `user`, and the write that opens it unless it is there.
pub(crate) fn open_direct(
    engine: &Engine,
    user: UserId,
) -> Result<(ChannelId, Vec<Op>), &'static str> {
    let model = engine.model();
    let channel = direct_channel(model.me(), user);
    if model.channel(channel).is_some() {
        return Ok((channel, Vec::new()));
    }
    let member = model.member(user).ok_or(GONE)?;
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    if !can_open_direct(&me, user, member.status) {
        return Err(NOT_ALLOWED);
    }
    Ok((channel, vec![Op::OpenDirect { user }]))
}

pub(crate) fn create_channel(
    engine: &Engine,
    name: &str,
    private: bool,
    mut members: Vec<UserId>,
) -> Result<(ChannelId, Op), String> {
    let model = engine.model();
    let kind = if private {
        ChannelKind::Private
    } else {
        ChannelKind::Public
    };
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    if !can_create_channel(&me, kind) {
        return Err(NOT_ALLOWED.into());
    }
    let name = channel_name(name).map_err(sentence)?;
    if model.channels().iter().any(|channel| channel.name == name) {
        return Err(format!("There is a channel called {name} already."));
    }
    members.sort_unstable();
    members.dedup();
    members.retain(|user| *user != me.user);
    if members.len() > CHANNEL_START_MAX {
        return Err(format!(
            "A channel can start with {CHANNEL_START_MAX} people."
        ));
    }
    let room = Room { kind, member: true };
    let welcome = |user: &UserId| {
        let member = model.member(*user);
        member.is_some_and(|member| {
            can_add_to_channel(&me, room, model.held(member).kind, member.status)
        })
    };
    if !members.iter().all(welcome) {
        return Err("Someone you chose cannot be added to a channel.".into());
    }
    let id = ChannelId::from_uuid(Uuid::now_v7());
    let op = Op::CreateChannel {
        id,
        kind,
        name,
        topic: String::new(),
        members,
        voice: false,
    };
    Ok((id, op))
}

/// Marks a channel read, and with the answers to `thread` on screen, what told of them.
pub(crate) fn read_chat(engine: &Engine, channel: ChannelId, thread: Option<MessageId>) -> Vec<Op> {
    let model = engine.model();
    let told: Vec<_> = model
        .chat_notices()
        .into_iter()
        .filter(|notice| thread.is_some() && notice.thread == thread)
        .filter(|notice| !model.notice_read(notice))
        .map(|notice| notice.id)
        .collect();
    let told = told
        .chunks(READ_BATCH_MAX)
        .map(|ids| Op::ReadNotifications {
            ids: ids.to_vec(),
            read: true,
        });
    model
        .read_channel(channel)
        .into_iter()
        .chain(told)
        .collect()
}

/// Whether this person may send a file to `channel`.
pub(crate) fn may_upload(engine: &Engine, channel: ChannelId) -> Result<(), &'static str> {
    open_room(&engine.model(), channel, can_post)
}
