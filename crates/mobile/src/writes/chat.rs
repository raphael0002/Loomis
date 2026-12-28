//! Messages, channels and what people do with them.
use std::collections::HashSet;

use client::{Engine, Model};
use domain::{
    Actor, AttachmentId, CHANNEL_START_MAX, ChannelId, ChannelKind, FILES_PER_MESSAGE_MAX,
    FORWARD_MAX, IssueId, MENTIONS_MAX, MESSAGE_MAX, MessageId, PINS_MAX, ProjectId,
    REACTIONS_PER_MESSAGE_MAX, READ_BATCH_MAX, Room, TITLE_MAX, UserId, Writers,
    can_add_to_channel, can_create_channel, can_delete_message, can_edit_message,
    can_manage_channel, can_mark_message, can_mute, can_open_direct, can_post, can_reply,
    can_shout, channel_name, direct_channel, mention_handles, message_emoji, message_text,
};
use protocol::{MessageRow, Op};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED, new_task, sentence};
use crate::{
    mentions::{Named, to_handles},
    message::{Call, Draft},
    parcels::Parcel,
    rich::drawn_handles,
    screens::View,
};

/// The writes of a call about messages.
pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    let op = match call {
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
            // What happened can be taken away too.
            let row = readable(model, id)?;
            open_room(model, row.channel, |me, room| {
                can_delete_message(me, room, row.author)
            })?;
            Op::DeleteMessage { id, deleted: true }
        }
        Call::ReactMessage { id, emoji, on } => {
            let row = message(model, id, |me, room, _| can_post(me, room))?;
            let emoji = message_emoji(&emoji).ok_or("Loomis does not have that emoji.")?;
            let known = row.reactions.iter().any(|one| one.emoji == emoji);
            if on && !known && row.reactions.len() >= REACTIONS_PER_MESSAGE_MAX {
                return Err(format!(
                    "A message can have {REACTIONS_PER_MESSAGE_MAX} different emoji."
                ));
            }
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
        Call::PinMessage { id, on } => {
            let row = message(model, id, |me, room, _| can_mark_message(me, room))?;
            let pins = i64::try_from(model.pins(row.channel).len()).unwrap_or(i64::MAX);
            if on && pins >= PINS_MAX {
                return Err(format!(
                    "A channel can have {PINS_MAX} pinned messages. Unpin one first."
                ));
            }
            Op::PinMessage { id, on }
        }
        Call::SaveMessage { id, on } => {
            if on {
                message(model, id, |_, _, _| true)?;
            }
            Op::SaveMessage { id, on }
        }
        Call::UnreadFrom { id } => {
            let row = message(model, id, |_, room, row| {
                room.member && row.thread.is_none()
            })?;
            Op::UnreadFrom { id: row.id }
        }
        Call::ForwardMessage {
            id,
            chats,
            people,
            note,
        } => return forward(model, view, id, chats, &people, &note),
        call @ Call::SendMessage { .. } => post(model, view, call)?,
        other => channel(model, other)?,
    };
    Ok(vec![op])
}

/// Sends what was written.
fn post(model: &Model, view: &View, call: Call) -> Result<Op, String> {
    let Call::SendMessage {
        channel,
        thread,
        text,
        mentions,
        files,
        task,
        reply_to,
        quiet,
        shout,
    } = call
    else {
        return Err(UNEXPECTED.into());
    };
    open_room(model, channel, can_post)?;
    if shout.is_some() {
        open_room(model, channel, can_shout)?;
    }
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
    let thread = thread.map(|id| root_of(model, channel, id)).transpose()?;
    // What it replied to may be gone by now; the words still go out.
    let reply_to = reply_to.filter(|id| {
        model.message(*id).is_some_and(|row| {
            let beside = can_reply(thread, row.id, row.thread);
            row.channel == channel && beside && !row.deleted && row.event.is_none()
        })
    });
    Ok(Op::PostMessage {
        id: MessageId::from_uuid(Uuid::now_v7()),
        channel,
        thread,
        text,
        mentions,
        files,
        card: task,
        share: None,
        reply_to,
        quiet: quiet && reply_to.is_some(),
        shout,
    })
}

/// What a person hears of a channel, and who writes in it.
fn channel(model: &Model, call: Call) -> Result<Op, String> {
    let op = match call {
        Call::MuteChat { channel, until_ms } => {
            open_room(model, channel, |_, room| room.member)?;
            let now = client::now_ms();
            if until_ms.is_some_and(|until| until <= now || !can_mute(until, now)) {
                return Err("Choose a time within a year.".into());
            }
            Op::MuteChannel { channel, until_ms }
        }
        Call::SetChatRings { channel, on } => {
            open_room(model, channel, |_, room| room.member)?;
            Op::SetChannelRings { channel, on }
        }
        Call::SetRingsFrom { from } => Op::SetRingsFrom { from },
        Call::SetWriters {
            channel,
            everyone,
            people,
        } => {
            let row = model.channel(channel).ok_or(GONE)?;
            open_room(model, channel, |me, room| {
                can_manage_channel(me, room, row.creator)
            })?;
            let members = model.channel_members(channel);
            if !people.iter().all(|user| members.contains(user)) {
                return Err("Someone you chose is not in this channel.".into());
            }
            Op::SetChannelWriters {
                channel,
                writers: if everyone {
                    Writers::Everyone
                } else {
                    Writers::Chosen
                },
                people,
            }
        }
        Call::NotifyChat { channel, notify } => {
            open_room(model, channel, |_, room| room.member)?;
            Op::SetChannelNotify { channel, notify }
        }
        _ => return Err(UNEXPECTED.into()),
    };
    Ok(op)
}

/// Passes a message on to `chats` and `people`, with `note` above it.
fn forward(
    model: &Model,
    view: &View,
    id: MessageId,
    mut chats: Vec<ChannelId>,
    people: &[UserId],
    note: &str,
) -> Result<Vec<Op>, String> {
    let row = readable(model, id)?;
    if row.event.is_some() {
        return Err(NOT_ALLOWED.into());
    }
    let share = view
        .passes_on(row)
        .ok_or("That message cannot be forwarded.")?;
    let mut ops = Vec::new();
    for user in people {
        let (direct, op) = direct(model, *user)?;
        ops.extend(op);
        chats.push(direct);
    }
    let mut seen = HashSet::new();
    chats.retain(|channel| seen.insert(*channel));
    if chats.is_empty() {
        return Err("Choose where to send it.".into());
    }
    if chats.len() > FORWARD_MAX {
        return Err(format!("A message can go to {FORWARD_MAX} places at once."));
    }
    for channel in chats {
        // A direct channel that `ops` opens first is not here yet.
        if model.channel(channel).is_some() {
            open_room(model, channel, can_post)?;
        } else if !ops
            .iter()
            .any(|op| matches!(op, Op::OpenDirect { user } if direct_channel(model.me(), *user) == channel))
        {
            return Err(GONE.into());
        }
        let (text, mentions) = written(model, view, channel, note, &[], None, true)?;
        ops.push(Op::PostMessage {
            id: MessageId::from_uuid(Uuid::now_v7()),
            channel,
            thread: None,
            text,
            mentions,
            files: Vec::new(),
            card: None,
            share: Some(share),
            reply_to: None,
            quiet: false,
            shout: None,
        });
    }
    Ok(ops)
}

/// The message `id`, which this person can read, also in an archived channel.
fn readable(model: &Model, id: MessageId) -> Result<&MessageRow, &'static str> {
    model.message(id).filter(|row| !row.deleted).ok_or(GONE)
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

/// The message `id`, when `rule` lets this person do something with it. What happened in a channel
/// is no one's message.
fn message(
    model: &Model,
    id: MessageId,
    rule: impl Fn(&Actor, Room, &MessageRow) -> bool,
) -> Result<&MessageRow, &'static str> {
    let row = readable(model, id)?;
    open_room(model, row.channel, |me, room| {
        row.event.is_none() && rule(me, room, row)
    })?;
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
    let drawn = drawn_handles(&text);
    let mut typed = mention_handles(&text);
    typed.retain(|handle| {
        drawn.contains(handle) && !named.iter().any(|one| one.handle.as_ref() == Some(handle))
    });
    let mut mentions = model.channel_readers(channel);
    mentions.retain(|user| {
        let handle = || view.named(*user).and_then(|one| one.handle);
        let told = |one: &Named| one.handle.as_ref().is_none_or(|own| drawn.contains(own));
        named.iter().any(|one| one.user == *user && told(one))
            || handle().is_some_and(|handle| typed.contains(&handle))
    });
    mentions.truncate(MENTIONS_MAX);
    Ok((text, mentions))
}

/// What was written in a chat and not sent, with first names; `None` when nothing is kept.
pub(crate) fn draft(
    engine: &Engine,
    channel: ChannelId,
    thread: Option<MessageId>,
) -> Option<Draft> {
    let kept = engine.draft(channel, thread)?;
    let model = engine.model();
    let (text, mentions) = View::new(&model).shown_text(&kept.text, &[]);
    Some(Draft {
        text,
        mentions,
        reply_to: kept.reply_to,
        quiet: kept.quiet,
    })
}

/// Keeps `draft` with handles, so it means the same people later.
pub(crate) fn save_draft(
    engine: &Engine,
    channel: ChannelId,
    thread: Option<MessageId>,
    draft: &Draft,
) {
    let text = {
        let model = engine.model();
        let view = View::new(&model);
        let people: Vec<_> = draft
            .mentions
            .iter()
            .filter_map(|id| view.named(*id))
            .collect();
        to_handles(&draft.text, &people).0
    };
    let kept = client::Draft {
        text,
        reply_to: draft.reply_to,
        quiet: draft.quiet,
    };
    // An empty one takes the kept one away.
    engine.save_draft(channel, thread, Some(kept));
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
    let (channel, op) = direct(&engine.model(), user)?;
    Ok((channel, op.into_iter().collect()))
}

fn direct(model: &Model, user: UserId) -> Result<(ChannelId, Option<Op>), &'static str> {
    let channel = direct_channel(model.me(), user);
    if model.channel(channel).is_some() {
        return Ok((channel, None));
    }
    let member = model.member(user).ok_or(GONE)?;
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    if !can_open_direct(&me, user, member.status) {
        return Err(NOT_ALLOWED);
    }
    Ok((channel, Some(Op::OpenDirect { user })))
}

pub(crate) fn create_channel(
    engine: &Engine,
    name: &str,
    private: bool,
    mut members: Vec<UserId>,
    voice: bool,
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
    if voice && !model.voice_offered() {
        return Err("This server has no calls.".into());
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
    let room = Room::new(kind, true);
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
        voice,
    };
    Ok((id, op))
}

/// The write that puts this person into an open channel whose call they are in; none when they are
/// in it, or may not be.
pub(crate) fn belong(engine: &Engine, channel: ChannelId) -> Option<Op> {
    let model = engine.model();
    let place = model.actor(None).zip(model.room(channel));
    let joins = place.is_some_and(|(me, room)| {
        !room.member && can_add_to_channel(&me, room, me.kind, me.status)
    });
    let op = Op::SetChannelMember {
        channel,
        user: model.me(),
        on: true,
    };
    joins.then_some(op)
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
        .chain(model.missed_calls(channel))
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

/// The message of a file that is on the server now.
pub(crate) fn file_message(
    engine: &Engine,
    parcel: &Parcel,
    file: AttachmentId,
) -> Result<Vec<Op>, String> {
    let model = engine.model();
    let mut op = post(
        &model,
        &View::new(&model),
        Call::SendMessage {
            channel: parcel.channel,
            thread: parcel.thread,
            text: String::new(),
            mentions: Vec::new(),
            files: vec![file],
            task: None,
            reply_to: parcel.reply_to,
            quiet: parcel.quiet,
            shout: None,
        },
    )?;
    if let Op::PostMessage { id, .. } = &mut op {
        *id = parcel.id;
    }
    Ok(vec![op])
}

/// Whether this person may send a file to `channel`.
pub(crate) fn may_upload(engine: &Engine, channel: ChannelId) -> Result<(), &'static str> {
    open_room(&engine.model(), channel, can_post)
}
