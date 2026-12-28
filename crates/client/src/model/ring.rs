//! Who rings this person and whom they ring, as the UI reads it. The server tells all of it anew
//! at each change. What ends by the clock ends here by itself, so a card never outlives its ring,
//! even while this device cannot reach the server.
use std::collections::{HashMap, HashSet};

use domain::{
    Alone, ChannelId, ChannelKind, JOIN_MS, RingsFrom, UserId, alone, can_ring, direct_channel,
    has_calls,
};
use protocol::{NotRung, RingComing, RingGoing, RingState, Rings, WhyNotRung};

use super::Model;

/// One ring: into which channel, the other person, and when it ends by the server's clock.
pub(crate) type Key = (ChannelId, UserId, i64);

#[derive(Debug, Default)]
pub(super) struct Ringing {
    told: Rings,
    /// How often that was new.
    round: u64,
    /// How far the server's clock is ahead of this device's.
    ahead_ms: i64,
    /// What this person answered, stopped or put away on this device.
    closed: HashSet<Key>,
    /// Until when they may not ring someone again.
    waits: HashMap<UserId, i64>,
    /// The direct call this person is alone in, since when by this device's clock.
    alone: Option<(ChannelId, i64)>,
}

impl Ringing {
    /// The server says it again after connecting. The rings themselves stay: they go on without
    /// this device.
    pub(super) fn forget_live(&mut self) {
        self.told.now_ms = 0;
        self.alone = None;
    }

    /// `user` came into the call of `channel` and left it: the ring they accepted is over.
    pub(super) fn left(&mut self, channel: ChannelId, user: UserId) {
        let going = self.told.going.iter();
        let over = going.filter(|ring| {
            ring.state == RingState::Accepted && (ring.channel, ring.user) == (channel, user)
        });
        let over = over.map(|ring| (ring.channel, ring.user, ring.until_ms));
        self.closed.extend(over);
    }

    fn here(&self, server_ms: i64) -> i64 {
        server_ms - self.ahead_ms
    }

    /// Ends with the clock of this device, like all that the queries below give out.
    fn coming(&self, now_ms: i64) -> impl Iterator<Item = RingComing> {
        let open = self.told.coming.iter().copied();
        let open = open.filter(|ring| {
            let key = (ring.channel, ring.by, ring.until_ms);
            !self.closed.contains(&key)
        });
        let open = open.map(|ring| RingComing {
            until_ms: self.here(ring.until_ms),
            ..ring
        });
        open.filter(move |ring| ring.until_ms > now_ms)
    }

    fn going(&self, now_ms: i64) -> impl Iterator<Item = RingGoing> {
        let shown = self.told.going.iter().filter(|ring| {
            let key = (ring.channel, ring.user, ring.until_ms);
            !self.closed.contains(&key)
        });
        // Whoever accepted and still is not there does not come any more.
        let shown = shown.filter(move |ring| {
            ring.state != RingState::Accepted || self.here(ring.until_ms) + JOIN_MS > now_ms
        });
        shown.map(move |ring| {
            let until_ms = self.here(ring.until_ms);
            let over = ring.state == RingState::Ringing && until_ms <= now_ms;
            RingGoing {
                until_ms,
                state: match &ring.state {
                    _ if over => RingState::NoAnswer,
                    RingState::Quiet { until_ms } => RingState::Quiet {
                        until_ms: until_ms.map(|until| self.here(until)),
                    },
                    state => state.clone(),
                },
                ..*ring
            }
        })
    }
}

impl Model {
    /// The calls that ring for this person now, the first one first. `until_ms` is by this
    /// device's clock. The one they are in the call of already is not among them, nor is one whose
    /// conversation is still on its way here: a first call is rung before it comes.
    pub fn rings_coming(&self) -> Vec<RingComing> {
        self.rings_coming_at(crate::now_ms())
    }

    pub(crate) fn rings_coming_at(&self, now_ms: i64) -> Vec<RingComing> {
        let here = self.chat.voice_of(self.me);
        let coming = self.chat.ringing.coming(now_ms);
        coming
            .filter(|ring| Some(ring.channel) != here && self.is_here(ring.channel))
            .collect()
    }

    fn is_here(&self, channel: ChannelId) -> bool {
        self.channel(channel).is_some_and(|row| {
            row.kind != ChannelKind::Direct || self.direct_with(channel).is_some()
        })
    }

    /// Whom this person rings into a call, and how it went for those they rang before; until they
    /// put it away with [`Engine::close_ring`](crate::Engine::close_ring), or the call is over.
    pub fn rings_going(&self, channel: ChannelId) -> Vec<RingGoing> {
        self.rings_going_at(channel, crate::now_ms())
    }

    pub(crate) fn rings_going_at(&self, channel: ChannelId, now_ms: i64) -> Vec<RingGoing> {
        let going = self.chat.ringing.going(now_ms);
        going.filter(|ring| ring.channel == channel).collect()
    }

    /// The channels of [`Model::rings_going`].
    pub fn ringing_into(&self) -> Vec<ChannelId> {
        let mut channels = Vec::new();
        for ring in self.chat.ringing.going(crate::now_ms()) {
            if !channels.contains(&ring.channel) {
                channels.push(ring.channel);
            }
        }
        channels
    }

    /// When the next ring ends by itself, by this device's clock.
    pub(crate) fn ring_ends(&self, now_ms: i64) -> Option<i64> {
        let ringing = &self.chat.ringing;
        let going = ringing.going(now_ms);
        let going = going.filter(|ring| ring.state == RingState::Ringing);
        let ends = ringing.coming(now_ms).map(|ring| ring.until_ms);
        ends.chain(going.map(|ring| ring.until_ms)).min()
    }

    /// Whether a channel can have a call: a voice channel, or a conversation of two.
    pub fn has_calls(&self, channel: ChannelId) -> bool {
        let row = self.channel(channel);
        row.is_some_and(|row| has_calls(row.kind, row.voice))
    }

    /// Whether this person may ring `user` into a channel: both read it. For the conversation of
    /// these two it may not exist yet.
    pub fn may_ring(&self, channel: ChannelId, user: UserId) -> bool {
        let Some((actor, other)) = self.actor(None).zip(self.member(user)) else {
            return false;
        };
        let other = self.acting(other, None);
        match self.channel(channel) {
            Some(row) if row.archived => false,
            Some(row) => {
                has_calls(row.kind, row.voice)
                    && can_ring(
                        &actor,
                        self.room_of(row, self.me),
                        &other,
                        self.room_of(row, user),
                    )
            }
            None => {
                let room = domain::Room::new(domain::ChannelKind::Direct, true);
                channel == direct_channel(self.me, user) && can_ring(&actor, room, &other, room)
            }
        }
    }

    /// From when on this person may ring `user` again, by this device's clock, when the server
    /// said that they did so too often.
    pub fn ring_again_at(&self, user: UserId) -> Option<i64> {
        let ringing = &self.chat.ringing;
        let at = ringing.here(*ringing.waits.get(&user)?);
        (at > crate::now_ms()).then_some(at)
    }

    /// Whose calls ring for this person.
    pub fn rings_from(&self) -> RingsFrom {
        self.shown.rings_from
    }

    /// Whether calls into a channel ring for this person, as they chose it for that channel. A
    /// muted one does not ring either.
    pub fn channel_rings(&self, channel: ChannelId) -> bool {
        !self.hears(channel).rings_off
    }

    /// The direct call that nobody but this person is in and that rings for nobody, and what the
    /// app does about it by now.
    pub fn alone(&self) -> Option<(ChannelId, Alone)> {
        self.alone_at(crate::now_ms())
    }

    pub(crate) fn alone_at(&self, now_ms: i64) -> Option<(ChannelId, Alone)> {
        let (channel, since) = self.chat.ringing.alone?;
        let ringing = &self.chat.ringing;
        let rings = ringing.told.going.iter().filter(|ring| {
            // Until such a ring ends someone may still come.
            ring.channel == channel
                && matches!(ring.state, RingState::Ringing | RingState::NoAnswer)
        });
        let ends = rings.map(|ring| ringing.here(ring.until_ms));
        let since = ends.max().map_or(since, |end| end.max(since));
        Some((channel, alone(since, now_ms)))
    }

    /// How far the server's clock is ahead of this device's, once it was told.
    pub fn server_ahead_ms(&self) -> Option<i64> {
        let ringing = &self.chat.ringing;
        (ringing.told.now_ms != 0).then_some(ringing.ahead_ms)
    }

    /// How often the server told something new: a timer for rings from before is done.
    pub(crate) const fn ring_round(&self) -> u64 {
        self.chat.ringing.round
    }

    /// Takes what the server told, unless something newer is here: an answer over HTTP and a
    /// message of the open connection may pass each other.
    pub(crate) fn take_rings(&mut self, told: Rings, now_ms: i64) {
        let ringing = &mut self.chat.ringing;
        if told.now_ms < ringing.told.now_ms {
            return;
        }
        ringing.round += 1;
        ringing.ahead_ms = told.now_ms - now_ms;
        let coming = told.coming.iter();
        let going = told.going.iter();
        let known: HashSet<Key> = coming
            .map(|ring| (ring.channel, ring.by, ring.until_ms))
            .chain(going.map(|ring| (ring.channel, ring.user, ring.until_ms)))
            .collect();
        ringing.closed.retain(|key| known.contains(key));
        ringing.told = told;
    }

    /// Keeps until when this person has to wait before they ring someone again.
    pub(crate) fn wait_to_ring(&mut self, refused: &[NotRung]) {
        for no in refused {
            if let WhyNotRung::TooOften { again_ms } = no.why {
                self.chat.ringing.waits.insert(no.user, again_ms);
            }
        }
    }

    /// Hides what rings for this person into a channel, or whom they ring: they answered or
    /// stopped it on this device, which need not wait for the server. Gives back what it hid.
    pub(crate) fn hide_rings(
        &mut self,
        channel: ChannelId,
        coming: bool,
        user: Option<UserId>,
    ) -> Vec<Key> {
        let told = &self.chat.ringing.told;
        let mine = |of: ChannelId, who: UserId| of == channel && user.is_none_or(|u| u == who);
        let keys: Vec<Key> = if coming {
            let rings = told
                .coming
                .iter()
                .filter(|ring| mine(ring.channel, ring.by));
            rings.map(|r| (r.channel, r.by, r.until_ms)).collect()
        } else {
            let rings = told.going.iter().filter(|r| mine(r.channel, r.user));
            rings.map(|r| (r.channel, r.user, r.until_ms)).collect()
        };
        self.chat.ringing.closed.extend(&keys);
        keys
    }

    /// Shows them again: the server did not take it.
    pub(crate) fn show_rings(&mut self, keys: &[Key]) {
        for key in keys {
            self.chat.ringing.closed.remove(key);
        }
    }

    /// Someone came into a call or left one.
    pub(super) fn see_alone(&mut self, now_ms: i64) {
        let here = self.chat.voice_of(self.me);
        let direct = here.filter(|&channel| self.direct_with(channel).is_some());
        let alone = direct.filter(|&channel| self.in_voice(channel).len() == 1);
        let since = self.chat.ringing.alone;
        self.chat.ringing.alone = alone.map(|channel| match since {
            Some((of, since)) if of == channel => (of, since),
            _ => (channel, now_ms),
        });
    }
}

#[cfg(test)]
mod tests;
