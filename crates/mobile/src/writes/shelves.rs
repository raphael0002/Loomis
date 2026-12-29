//! How this person sorts their channels: favourites, and groups of their own.
use client::{Model, Shelf, shelf_of, shelve};
use domain::{
    CHANNEL_GROUP_NAME_MAX, CHANNEL_GROUPS_MAX, ChannelId, DomainError, channel_group_name,
};
use protocol::{ChannelGroup, ChannelLayout, Op};
use uuid::Uuid;

use super::{GONE, UNEXPECTED};
use crate::message::Extra;

/// The write that sorts the channels as `call` says; `None` when that changes nothing.
pub(super) fn sort_op(model: &Model, call: Extra) -> Result<Option<Op>, String> {
    let known = |channel| {
        let member = model.room(channel).is_some_and(|room| room.member);
        if member { Ok(()) } else { Err(GONE) }
    };
    let now = model.channel_layout();
    let mut layout = now.clone();
    match call {
        Extra::Favour { channel, on } => {
            known(channel)?;
            if on != model.is_favourite(channel) {
                shelve(&mut layout, channel, on.then_some(Shelf::Favourites), None);
            }
        }
        Extra::MoveToGroup { channel, group } => {
            known(channel)?;
            if let Some(id) = group {
                named(&mut layout, id)?;
            }
            let to = group.map(Shelf::Group);
            if shelf_of(&layout, channel) != to {
                shelve(&mut layout, channel, to, None);
            }
        }
        Extra::MoveInGroup { channel, up } => {
            step(&mut layout, channel, up, |other| known(other).is_ok());
        }
        Extra::MakeGroup { name, channel } => {
            if layout.groups.len() >= CHANNEL_GROUPS_MAX {
                return Err(format!("There can be at most {CHANNEL_GROUPS_MAX} groups."));
            }
            let id = Uuid::now_v7();
            layout.groups.push(ChannelGroup {
                id,
                name: group_name(&name)?,
                channels: Vec::new(),
            });
            if let Some(channel) = channel {
                known(channel)?;
                shelve(&mut layout, channel, Some(Shelf::Group(id)), None);
            }
        }
        Extra::NameGroup { id, name } => {
            let name = group_name(&name)?;
            named(&mut layout, id)?.name = name;
        }
        Extra::RemoveGroup { id } => layout.groups.retain(|group| group.id != id),
        _ => return Err(UNEXPECTED.into()),
    }
    Ok((layout != *now).then_some(Op::SortChannels { layout }))
}

fn named(layout: &mut ChannelLayout, id: Uuid) -> Result<&mut ChannelGroup, &'static str> {
    let mut groups = layout.groups.iter_mut();
    groups.find(|group| group.id == id).ok_or(GONE)
}

fn group_name(typed: &str) -> Result<String, String> {
    match channel_group_name(typed) {
        Ok(name) => Ok(name.to_owned()),
        Err(DomainError::EmptyName) => Err("Give the group a name first.".into()),
        Err(_) => Err(format!(
            "A name can have at most {CHANNEL_GROUP_NAME_MAX} letters."
        )),
    }
}

/// Moves `channel` past its neighbour on its shelf. One that is not `shown` is no neighbour.
fn step(
    layout: &mut ChannelLayout,
    channel: ChannelId,
    up: bool,
    shown: impl Fn(ChannelId) -> bool,
) {
    let to = shelf_of(layout, channel);
    let shelf = match to {
        Some(Shelf::Favourites) => &layout.favourites,
        Some(Shelf::Group(id)) => {
            let Some(group) = layout.groups.iter().find(|group| group.id == id) else {
                return;
            };
            &group.channels
        }
        None => return,
    };
    let seen: Vec<_> = shelf.iter().copied().filter(|one| shown(*one)).collect();
    let Some(at) = seen.iter().position(|one| *one == channel) else {
        return;
    };
    // Past the last one it stands before nothing.
    let before = if up {
        at.checked_sub(1).map(|at| seen[at])
    } else {
        seen.get(at + 2).copied()
    };
    if if up { at > 0 } else { at + 1 < seen.len() } {
        shelve(layout, channel, to, before);
    }
}

#[cfg(test)]
mod tests;
