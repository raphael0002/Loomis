//! What a channel is called, what it is for, and that it is no more.
use std::collections::HashSet;

use client::Model;
use domain::{
    CALL_PLACES_MIN, CHANNEL_NAME_MAX, CHANNEL_TOPIC_MAX, ChannelId, DomainError, RINGS_AT_ONCE,
    UserId, VOICE_MAX, can_limit_call, can_manage_channel, channel_name, channel_topic,
};
use protocol::Op;

use super::{GONE, NOT_ALLOWED, UNEXPECTED};
use crate::{mentions::first_name, message::Call};

pub(super) fn ops(model: &Model, call: Call) -> Result<Vec<Op>, String> {
    match call {
        Call::EditChannel {
            channel,
            name,
            topic,
            places,
        } => {
            managed(model, channel)?;
            let name = name_of(model, &name, Some(channel))?;
            let topic = channel_topic(&topic)
                .map_err(|_| {
                    format!("A topic is one line of at most {CHANNEL_TOPIC_MAX} letters.")
                })?
                .to_owned();
            if places.is_some_and(|most| !can_limit_call(most)) {
                return Err(format!(
                    "A call can be limited to between {CALL_PLACES_MIN} and {VOICE_MAX} people."
                ));
            }
            let row = model.channel(channel).ok_or(GONE)?;
            let mut ops = Vec::new();
            if row.name != name || row.topic != topic {
                ops.push(Op::UpdateChannel {
                    id: channel,
                    name: (row.name != name).then_some(name),
                    topic: (row.topic != topic).then_some(topic),
                    archived: None,
                });
            }
            if row.voice && row.call_places != places {
                ops.push(Op::SetCallPlaces {
                    channel,
                    most: places,
                });
            }
            Ok(ops)
        }
        Call::ArchiveChannel { channel } => {
            managed(model, channel)?;
            Ok(vec![Op::UpdateChannel {
                id: channel,
                name: None,
                topic: None,
                archived: Some(true),
            }])
        }
        _ => Err(UNEXPECTED.into()),
    }
}

fn managed(model: &Model, channel: ChannelId) -> Result<(), &'static str> {
    let row = model.channel(channel).filter(|row| !row.archived);
    let row = row.ok_or(GONE)?;
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    let room = model.room(channel).ok_or(GONE)?;
    let may = can_manage_channel(&me, room, row.creator);
    may.then_some(()).ok_or(NOT_ALLOWED)
}

/// `raw` as a channel's name that no other than `editing` has.
fn name_of(model: &Model, raw: &str, editing: Option<ChannelId>) -> Result<String, String> {
    let name = channel_name(raw).map_err(|error| match error {
        DomainError::EmptyName => "Give the channel a name first.".to_owned(),
        _ => format!("A name can have at most {CHANNEL_NAME_MAX} letters."),
    })?;
    let mut others = model.channels().into_iter();
    if others.any(|row| Some(row.id) != editing && row.name == name) {
        return Err(format!("There is already a channel called {name}."));
    }
    Ok(name)
}

/// What the channel of a call with `users` is named: `raw`, or after them.
pub(crate) fn call_name(model: &Model, raw: &str, users: &[UserId]) -> Result<String, String> {
    if users.is_empty() {
        return Err("Choose whom to call.".into());
    }
    if users.len() > RINGS_AT_ONCE {
        return Err(format!(
            "You can call at most {RINGS_AT_ONCE} people at once."
        ));
    }
    if !raw.trim().is_empty() {
        return name_of(model, raw, None);
    }
    let names = users.iter().take(3).filter_map(|user| model.member(*user));
    let names: Vec<_> = names.map(|member| first_name(&member.name)).collect();
    let name = format!("call {}", names.join(" "));
    // The rest is for a number behind it.
    let short: String = name.chars().take(CHANNEL_NAME_MAX - 4).collect();
    let taken = model.channels().into_iter();
    let taken: HashSet<_> = taken.map(|row| row.name.as_str()).collect();
    let mut numbered = (1..1000).map(|at| match at {
        1 => short.clone(),
        at => format!("{short} {at}"),
    });
    let free = numbered.find_map(|name| {
        let name = channel_name(&name).ok()?;
        (!taken.contains(name.as_str())).then_some(name)
    });
    free.ok_or_else(|| "Give the call a name.".into())
}
