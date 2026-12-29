//! Who is in a channel, who moderates it, and keeping someone out.
use client::Model;
use domain::{
    ChannelId, TIME_OUTS_MS, UserId, WIPE_DAYS, can_add_to_channel, can_read_channel,
    moderation_reason,
};
use protocol::Op;

use super::{GONE, NOT_ALLOWED, UNEXPECTED};
use crate::{
    message::{Call, Keep, KeepOut},
    screens::View,
};

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    match call {
        Call::SetChannelMember { channel, user, on } => {
            member(model, channel, user, on)?;
            Ok(vec![Op::SetChannelMember { channel, user, on }])
        }
        Call::SetManager { channel, user, on } => {
            let row = model.channel(channel).ok_or(GONE)?;
            let me = model.actor(None).ok_or(NOT_ALLOWED)?;
            if row.archived || !view.names_manager(&me, row, user) {
                return Err(NOT_ALLOWED.into());
            }
            Ok(vec![Op::SetChannelManager { channel, user, on }])
        }
        Call::KeepOut(keep) => keep_out(model, keep),
        Call::LetIn { user, what } => let_in(model, user, what),
        _ => Err(UNEXPECTED.into()),
    }
}

fn member(model: &Model, channel: ChannelId, user: UserId, on: bool) -> Result<(), &'static str> {
    let row = model.channel(channel).filter(|row| !row.archived);
    let room = row.and_then(|row| model.room(row.id)).ok_or(GONE)?;
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    let other = model.member(user).ok_or(GONE)?;
    if on && model.is_banned(channel, user) {
        return Err("They are banned from this channel. Lift the ban first.");
    }
    let may = if on {
        can_add_to_channel(&me, room, model.held(other).kind, other.status)
    } else if user == me.user {
        can_read_channel(&me, room)
    } else {
        model.powers(Some(channel), user).remove
    };
    may.then_some(()).ok_or(NOT_ALLOWED)
}

fn keep_out(model: &Model, keep: KeepOut) -> Result<Vec<Op>, String> {
    let KeepOut { user, what, reason } = keep;
    permitted(model, user, &what)?;
    let reason = moderation_reason(&reason)
        .map_err(|_| "Write the reason in one line of at most 200 characters.")?
        .to_owned();
    let wipe = |channel, days: Option<u8>| match days {
        Some(days) if !WIPE_DAYS.contains(&days) => Err(UNEXPECTED.to_owned()),
        days => Ok(days.map(|days| Op::WipeMessages {
            user,
            channel,
            days: Some(days),
        })),
    };
    let (wipe, op) = match what {
        Keep::TimeOut { length_ms } => {
            let length = length_ms.filter(|length| TIME_OUTS_MS.contains(length));
            let until_ms = Some(client::now_ms() + length.ok_or(UNEXPECTED)?);
            let op = Op::TimeOut {
                user,
                until_ms,
                reason,
            };
            (None, op)
        }
        Keep::Channel { channel, wipe_days } => {
            let op = Op::BanFromChannel {
                channel,
                user,
                on: true,
                reason,
            };
            (wipe(Some(channel), wipe_days)?, op)
        }
        Keep::Suspend => {
            let op = Op::ArchiveMember {
                user,
                archived: true,
                reason,
            };
            (None, op)
        }
        Keep::Workspace { wipe_days } => {
            let op = Op::BanFromWorkspace {
                user,
                on: true,
                until_ms: None,
                reason,
            };
            (wipe(None, wipe_days)?, op)
        }
    };
    // Before the ban: whoever is banned is nobody's to moderate any more.
    Ok(wipe.into_iter().chain([op]).collect())
}

fn let_in(model: &Model, user: UserId, what: Keep) -> Result<Vec<Op>, String> {
    permitted(model, user, &what)?;
    let reason = String::new();
    Ok(vec![match what {
        Keep::TimeOut { .. } => Op::TimeOut {
            user,
            until_ms: None,
            reason,
        },
        Keep::Channel { channel, .. } => Op::BanFromChannel {
            channel,
            user,
            on: false,
            reason,
        },
        Keep::Suspend => Op::ArchiveMember {
            user,
            archived: false,
            reason,
        },
        Keep::Workspace { .. } => Op::BanFromWorkspace {
            user,
            on: false,
            until_ms: None,
            reason,
        },
    }])
}

fn permitted(model: &Model, user: UserId, what: &Keep) -> Result<(), &'static str> {
    let channel = match what {
        Keep::Channel { channel, .. } => Some(*channel),
        _ => None,
    };
    let powers = model.powers(channel, user);
    let may = match what {
        Keep::TimeOut { .. } => powers.time_out,
        Keep::Channel { .. } => powers.ban,
        Keep::Suspend => powers.suspend,
        Keep::Workspace { .. } => powers.ban_workspace,
    };
    may.then_some(()).ok_or(NOT_ALLOWED)
}
