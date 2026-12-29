//! Polls, and what else came to the chats later.
use client::Engine;
use domain::{
    DomainError, MessageId, POLL_OPTION_MAX, POLL_QUESTION_MAX, can_close_poll, can_post, can_vote,
    can_wait_until, is_vote, poll_open, poll_options, poll_question,
};
use protocol::Op;
use uuid::Uuid;

use super::{
    UNEXPECTED,
    chat::{message, open_room, root_of},
};
use crate::message::{Extra, NewPoll};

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
        Extra::SearchMessages { .. } => return Err(UNEXPECTED.into()),
    }))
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
    if poll.ends_ms.is_some_and(|at| !can_wait_until(at, now)) {
        return Err(soon(
            poll.ends_ms,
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
fn soon(at: Option<i64>, now: i64, over: &str) -> String {
    if at.is_some_and(|at| at > now) {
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
