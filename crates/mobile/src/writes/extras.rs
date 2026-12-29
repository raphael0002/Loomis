//! Polls, messages that wait for their time, reminders, and what else came to the chats later.
use client::{Engine, Model};
use domain::{
    DomainError, MessageId, POLL_OPTION_MAX, POLL_QUESTION_MAX, REMINDERS_MAX, SCHEDULED_MAX,
    can_close_poll, can_post, can_vote, can_wait_until, is_vote, poll_open, poll_options,
    poll_question,
};
use protocol::{Op, ScheduledMessageRow};
use uuid::Uuid;

use super::{
    GONE, UNEXPECTED,
    chat::{message, open_room, readable, root_of, written},
};
use crate::{
    message::{Draft, Extra, NewPoll},
    screens::View,
};

/// The write of a call that needs no server; `None` when nothing would change.
pub(crate) fn extra_op(engine: &Engine, call: Extra) -> Result<Option<Op>, String> {
    let model = engine.model();
    let now = client::now_ms();
    Ok(Some(match call {
        Extra::PostPoll(poll) => {
            open_room(&model, poll.channel, can_post)?;
            let thread = poll
                .thread
                .map(|id| root_of(&model, poll.channel, id))
                .transpose()?;
            post_poll(poll, thread, now)?
        }
        Extra::Vote { id, option } => {
            let row = message(&model, id, |me, room, _| can_vote(me, room))?;
            let poll = row.poll.as_deref().ok_or(UNEXPECTED)?;
            if !poll_open(poll.closed, poll.ends_ms, now) {
                return Err("This poll has ended.".into());
            }
            let chosen = after_tap(model.my_vote(poll), option, poll.many);
            if !is_vote(&chosen, poll.options.len(), poll.many) {
                return Err(UNEXPECTED.into());
            }
            Op::Vote { id, chosen }
        }
        Extra::ClosePoll { id } => {
            let row = message(&model, id, |me, room, row| {
                can_close_poll(me, room, row.author)
            })?;
            let poll = row.poll.as_deref().ok_or(UNEXPECTED)?;
            if !poll_open(poll.closed, poll.ends_ms, now) {
                return Ok(None);
            }
            Op::ClosePoll { id }
        }
        call @ (Extra::SendLater { .. }
        | Extra::MoveLater { .. }
        | Extra::SendWaiting { .. }
        | Extra::DropLater { .. }
        | Extra::Remind { .. }) => later_op(&model, call, now)?,
        Extra::SearchMessages { .. }
        | Extra::FinishVoice { .. }
        | Extra::SendVoice { .. }
        | Extra::HearVoice { .. } => return Err(UNEXPECTED.into()),
    }))
}

/// The writes for messages that wait for their time, and for reminders.
fn later_op(model: &Model, call: Extra, now: i64) -> Result<Op, String> {
    Ok(match call {
        Extra::SendLater {
            channel,
            thread,
            text,
            mentions,
            at_ms,
        } => {
            open_room(model, channel, can_post)?;
            let view = View::new(model);
            let (text, mentions) = written(model, &view, channel, &text, &mentions, None, false)?;
            if full(model.scheduled_messages().len(), SCHEDULED_MAX) {
                return Err(format!("At most {SCHEDULED_MAX} messages can wait."));
            }
            check_time(at_ms, now)?;
            Op::ScheduleMessage {
                id: new_message(),
                channel,
                thread: thread.map(|id| root_of(model, channel, id)).transpose()?,
                text,
                mentions,
                send_ms: at_ms,
            }
        }
        Extra::MoveLater { id, at_ms } => {
            let row = waiting(model, id)?.clone();
            check_time(at_ms, now)?;
            Op::ScheduleMessage {
                id,
                channel: row.channel,
                thread: row.thread,
                text: row.text,
                mentions: row.mentions,
                send_ms: at_ms,
            }
        }
        Extra::SendWaiting { id } => {
            let row = waiting(model, id)?.clone();
            open_room(model, row.channel, can_post)?;
            Op::PostMessage {
                id,
                channel: row.channel,
                thread: row.thread,
                text: row.text,
                mentions: row.mentions,
                files: Vec::new(),
                card: None,
                share: None,
                reply_to: None,
                quiet: false,
                shout: None,
            }
        }
        Extra::DropLater { id } => {
            waiting(model, id)?;
            Op::UnscheduleMessage { id }
        }
        Extra::Remind { id, at_ms } => {
            if let Some(at_ms) = at_ms {
                if readable(model, id)?.event.is_some() {
                    return Err(UNEXPECTED.into());
                }
                let new = model.reminder(id).is_none();
                if new && full(model.reminders().len(), REMINDERS_MAX) {
                    return Err(format!("You can have at most {REMINDERS_MAX} reminders."));
                }
                check_time(at_ms, now)?;
            }
            Op::RemindOfMessage { id, at_ms }
        }
        _ => return Err(UNEXPECTED.into()),
    })
}

/// What a message that waits says, to be written on.
pub(crate) fn waiting_words(engine: &Engine, id: MessageId) -> Result<Draft, String> {
    let model = engine.model();
    let row = waiting(&model, id)?;
    let (text, mentions) = View::new(&model).shown_text(&row.text, &row.mentions);
    Ok(Draft {
        text,
        mentions,
        ..Draft::default()
    })
}

fn waiting(model: &Model, id: MessageId) -> Result<&ScheduledMessageRow, &'static str> {
    // One that was sent meanwhile is a message.
    let row = model.scheduled_message(id).ok_or(GONE)?;
    if model.message(id).is_some() {
        return Err(GONE);
    }
    Ok(row)
}

fn full(count: usize, most: i64) -> bool {
    i64::try_from(count).unwrap_or(i64::MAX) >= most
}

fn check_time(at: i64, now: i64) -> Result<(), String> {
    if can_wait_until(at, now) {
        Ok(())
    } else {
        Err(untimely(at, now, "Choose a time that is still to come."))
    }
}

/// What is chosen once `option` is tapped: a tap on a chosen one takes it back.
fn after_tap(mut chosen: Vec<u8>, option: u8, many: bool) -> Vec<u8> {
    if chosen.contains(&option) {
        chosen.retain(|other| *other != option);
    } else if many {
        chosen.push(option);
        chosen.sort_unstable();
    } else {
        chosen = vec![option];
    }
    chosen
}

fn post_poll(poll: NewPoll, thread: Option<MessageId>, now: i64) -> Result<Op, String> {
    let question = poll_question(&poll.question).map_err(|error| match error {
        DomainError::EmptyMessage => "Write a question.".to_owned(),
        _ => format!("A question can have at most {POLL_QUESTION_MAX} letters."),
    })?;
    let options = poll_options(&poll.options).map_err(|error| match error {
        DomainError::EmptyName => "Write at least two options.".to_owned(),
        DomainError::SameOptionTwice => "Two options say the same.".to_owned(),
        _ => format!("An option can have at most {POLL_OPTION_MAX} letters."),
    })?;
    if let Some(at) = poll.ends_ms.filter(|at| !can_wait_until(*at, now)) {
        return Err(untimely(
            at,
            now,
            "The end is over already. Choose another.",
        ));
    }
    Ok(Op::PostPoll {
        id: new_message(),
        channel: poll.channel,
        thread,
        question: question.to_owned(),
        options,
        many: poll.many,
        secret: poll.secret,
        ends_ms: poll.ends_ms,
    })
}

/// Why nothing can wait until `at`.
fn untimely(at: i64, now: i64, over: &str) -> String {
    if at > now {
        "Choose a time within a year.".into()
    } else {
        over.into()
    }
}

fn new_message() -> MessageId {
    MessageId::from_uuid(Uuid::now_v7())
}

#[cfg(test)]
mod tests;
