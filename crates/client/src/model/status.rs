//! How present people are, as the server last told, and what this person chose about it.
use std::collections::HashMap;

use domain::{ChosenStatus, OFFLINE_AFTER_MS, Online, Presence, Shown, UserId, Whereabouts};
use protocol::{ClientMessage, StatusOf};

use super::Model;

#[derive(Debug, Default)]
pub(super) struct Statuses {
    told: HashMap<UserId, Shown>,
    /// The server told of everyone: one of version 0.2 only tells of who is there.
    whole: bool,
    /// When the connection ended, until there is one again.
    lost_ms: Option<i64>,
    /// Whether the server keeps what people choose, once that is known on this connection: one of
    /// version 0.2 does not.
    keeps: Option<bool>,
    mine: ChosenStatus,
    /// What this person chose here that the server did not answer yet.
    asked: Option<ChosenStatus>,
    asked_ms: i64,
}

impl Model {
    /// How present someone is. This person is where this device is: here, while it is connected.
    pub fn presence(&self, user: UserId) -> Presence {
        self.known(user, |shown| shown.presence)
    }

    /// The status someone has, as the others see it too: their text, until when they are not to be
    /// disturbed, when they were last here.
    pub fn status(&self, user: UserId) -> Shown {
        self.known(user, Clone::clone)
    }

    fn known<T>(&self, user: UserId, of: impl Fn(&Shown) -> T) -> T {
        let statuses = &self.statuses;
        if user == self.me && statuses.lost_ms.is_none() {
            // At once, before the server says the same to everyone.
            let chosen = statuses.asked.as_ref().unwrap_or(&statuses.mine);
            let here = Whereabouts {
                at: Online::Active,
                in_call: self.chat.voice_of(user).is_some(),
                last_seen_ms: None,
            };
            return of(&chosen.shown(here, crate::now_ms()));
        }
        match statuses.told.get(&user) {
            Some(shown) => of(shown),
            None => of(&Shown::default()),
        }
    }

    /// What this person set their status to, also while this device is offline. What is over by now
    /// is not in it.
    pub fn chosen_status(&self) -> ChosenStatus {
        let statuses = &self.statuses;
        let chosen = statuses.asked.as_ref().unwrap_or(&statuses.mine);
        chosen.clone().at(crate::now_ms())
    }

    /// Whether this person is not to be disturbed now: no sound, nothing over other windows.
    pub fn is_not_disturbed(&self) -> bool {
        let statuses = &self.statuses;
        let chosen = statuses.asked.as_ref().unwrap_or(&statuses.mine);
        chosen.quiet(crate::now_ms())
    }

    pub(crate) fn ask_status(&mut self, chosen: ChosenStatus) {
        self.statuses.asked = Some(chosen);
        self.statuses.asked_ms = crate::now_ms();
    }

    /// What the server is still to be told. A choice that is over meanwhile would only undo one
    /// that still stands.
    pub(crate) fn asked_status(&self) -> Option<ClientMessage> {
        let now = crate::now_ms();
        let asked = self.statuses.asked.as_ref();
        let status = asked.filter(|chosen| !chosen.is_over(now))?.clone();
        let age_ms = u64::try_from(now - self.statuses.asked_ms).unwrap_or_default();
        Some(ClientMessage::SetStatus { status, age_ms })
    }

    /// The server says what this person's status is set to: what they asked for, or what it was
    /// when it refused that.
    // ponytail: with two choices within one round trip the first shows again for its answer's
    // moment; number them if anybody ever sees that.
    pub(crate) fn see_chosen(&mut self, chosen: ChosenStatus) {
        self.statuses.asked = None;
        self.statuses.keeps = Some(true);
        self.statuses.mine = chosen;
    }

    pub(crate) fn see_statuses(&mut self, people: Vec<StatusOf>, whole: bool) {
        if whole {
            self.statuses.told.clear();
            self.statuses.whole = true;
        }
        let people = people.into_iter().map(|of| (of.user, of.status));
        self.statuses.told.extend(people);
    }

    /// What a server of version 0.2 tells.
    pub(crate) fn see_online(&mut self, user: UserId, online: Online) {
        let presence = Presence::from(online);
        self.statuses.told.insert(user, presence.into());
    }

    pub(crate) fn connected(&mut self) {
        self.statuses.lost_ms = None;
        self.statuses.keeps = None;
    }

    /// The server answered with what this device missed. One that keeps statuses said before what
    /// this person's is.
    pub(crate) fn caught_up(&mut self) {
        let statuses = &mut self.statuses;
        if *statuses.keeps.get_or_insert(false) {
            return;
        }
        statuses.asked = None;
        statuses.mine = ChosenStatus::default();
    }

    /// Whether a status can be set: false once the server showed that it is too old for it.
    pub fn keeps_status(&self) -> bool {
        self.statuses.keeps != Some(false)
    }

    /// Without a connection people stay as they were for as long as the server gives a device
    /// that lost its own. Whether that is over.
    pub(super) fn forget_statuses(&mut self, now_ms: i64) -> bool {
        let statuses = &mut self.statuses;
        let lost_ms = *statuses.lost_ms.get_or_insert(now_ms);
        let over = !statuses.whole || now_ms - lost_ms >= OFFLINE_AFTER_MS;
        if over {
            statuses.told.clear();
            statuses.whole = false;
        }
        over
    }
}

#[cfg(test)]
mod tests;
