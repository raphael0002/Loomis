//! A channel's own page, and the log of what was decided.
use domain::{
    Actor, ChannelId, ChannelKind, IssueId, Room, VOICE_MAX, Writers, can_add_to_channel,
    can_manage_channel, can_read_channel,
};
use protocol::{ChannelRow, MessageRow};

use super::{View, chat::by_name, file};
use crate::message::{
    Banned, ChannelData, Decision, DecisionsData, Person, Seated, Task, TaskFile,
};

/// Most tasks listed.
const TASKS: usize = 20;

impl View<'_> {
    pub(super) fn channel(&self, channel: ChannelId) -> Option<ChannelData> {
        let row = self.model.channel(channel)?;
        let (room, me) = (self.model.room(channel)?, self.model.actor(None)?);
        if row.archived || row.kind == ChannelKind::Direct || !can_read_channel(&me, room) {
            return None;
        }
        let marked = self.model.marked_messages(channel).into_iter();
        Some(ChannelData {
            chat: self.chat(row),
            made_by: row.creator.and_then(|user| self.person(user)),
            made_ms: row.created_ms,
            places: row.call_places,
            places_max: VOICE_MAX,
            pins: self.model.pins(channel).len(),
            decisions: marked.filter_map(|row| self.decision(row)).collect(),
            tasks: self.tasks_said(channel),
            files: self.files_sent(channel),
            people: self.seated(row),
            banned: self.banned(channel),
            can_manage: can_manage_channel(&me, room, row.creator),
            others: self.others(&me, room, channel),
            can_leave: room.member,
            chosen: row.writers == Writers::Chosen,
            writers: self.who_writes(row, room),
        })
    }

    pub(super) fn decisions(&self) -> DecisionsData {
        let decided = self.model.decisions().into_iter();
        DecisionsData {
            items: decided.filter_map(|row| self.decision(row)).collect(),
            loaded: self.model.has_decisions(),
            older: self.model.has_more_decisions(),
        }
    }

    fn decision(&self, row: &MessageRow) -> Option<Decision> {
        let mark = row.decided.as_ref().filter(|_| !row.deleted)?;
        let kept = self.kept(row)?;
        Some(Decision {
            message: kept.message,
            place: kept.place,
            by: self.person(mark.by),
            at_ms: mark.at_ms,
        })
    }

    fn tasks_said(&self, channel: ChannelId) -> Vec<Task> {
        let mut found: Vec<IssueId> = Vec::new();
        for row in self.model.messages(channel).into_iter().rev() {
            if found.len() >= TASKS {
                break;
            }
            if row.deleted {
                continue;
            }
            // Reading every text is slow; a task's key has a dash in it.
            let read = row.text.contains('-').then(|| self.text(row));
            let named = read.iter().flat_map(|text| text.tasks());
            for id in row.card.into_iter().chain(named) {
                if !found.contains(&id) {
                    found.push(id);
                }
            }
        }
        found.truncate(TASKS);
        found.into_iter().filter_map(|id| self.known(id)).collect()
    }

    fn files_sent(&self, channel: ChannelId) -> Vec<TaskFile> {
        let sent = self.model.channel_files(channel).into_iter();
        sent.map(|(message, one)| TaskFile {
            file: file(one.id, &one.name, one.size, &one.mime),
            by: self.person(message.author),
            created_ms: message.created_ms,
            can_change: false,
        })
        .collect()
    }

    /// Who can be added to `channel`, by name.
    fn others(&self, me: &Actor, room: Room, channel: ChannelId) -> Vec<Person> {
        let inside = self.model.channel_members(channel);
        let members = self.model.members();
        let mut people: Vec<_> = members
            .filter(|member| {
                let kind = self.model.held(member).kind;
                !inside.contains(&member.user)
                    && !self.model.is_banned(channel, member.user)
                    && can_add_to_channel(me, room, kind, member.status)
            })
            .filter_map(|member| self.person(member.user))
            .collect();
        people.sort_by(by_name);
        people
    }

    fn seated(&self, row: &ChannelRow) -> Vec<Seated> {
        let managers = self.model.channel_managers(row.id);
        let members = self.model.channel_members(row.id).into_iter();
        let mut people: Vec<_> = members
            .filter_map(|user| {
                let member = self.model.member(user)?;
                Some(Seated {
                    who: self.colleague(member)?,
                    moderates: Some(user) == row.creator || managers.contains(&user),
                })
            })
            .collect();
        let me = self.model.me();
        people.sort_by_cached_key(|one| {
            let person = &one.who.person;
            (person.id != me, person.name.to_lowercase(), person.id)
        });
        people
    }

    fn banned(&self, channel: ChannelId) -> Vec<Banned> {
        let bans = self.model.channel_bans(channel).into_iter();
        bans.map(|ban| Banned {
            user: ban.user,
            person: self.person(ban.user),
            by: self.person(ban.by),
            at_ms: ban.at_ms,
            reason: ban.reason.clone(),
        })
        .collect()
    }
}
