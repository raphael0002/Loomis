//! Who is online, who is typing, who is in which call and how, and who has which issue open, per
//! workspace. In memory only and rebuilt as clients reconnect; of all this, PostgreSQL keeps what a
//! person set their status to and when they were last here (`status`, ADR 0015).
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use domain::{
    ChannelId, ChosenStatus, IssueId, MessageId, OFFLINE_AFTER_MS, Online, Presence, ProjectId,
    Shown, Shows, UserId, Whereabouts,
};
use protocol::{CallNow, Here, InCall};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::mail;

/// Moves are small and frequent; a receiver that falls behind just misses some.
const BUFFER: usize = 256;
/// Whoever is back in a call this soon after their connection was lost was there all the time.
pub(crate) const AGAIN: Duration = Duration::from_secs(60);

/// Where a person is looking, on any of their devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) user: UserId,
    pub(crate) viewing: Option<(IssueId, ProjectId)>,
}

impl Seen {
    /// What a member who sees projects by `sees` may learn: the issue only if they can see its
    /// project, else that this person looks at nothing they share.
    pub(crate) fn told(&self, sees: impl Fn(ProjectId) -> bool) -> Option<IssueId> {
        self.viewing
            .filter(|&(_, project)| sees(project))
            .map(|(issue, _)| issue)
    }
}

/// Which voice channel a person is in, if any. Others hear of it also while they appear offline:
/// nobody listens unseen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Talk {
    pub(crate) user: UserId,
    pub(crate) channel: Option<ChannelId>,
}

/// What a workspace's sockets are told as it happens; each passes on what its member may know.
#[derive(Debug, Clone)]
pub(crate) enum Move {
    Looks(Seen),
    /// The statuses that changed, as others see them.
    Statuses(Arc<[(UserId, Shown)]>),
    /// Long enough after a start that whoever is not back is offline.
    Settled,
    /// This person set their status, or it ended.
    Chosen(UserId),
    Types {
        user: UserId,
        channel: ChannelId,
        thread: Option<MessageId>,
    },
    Talks(Talk),
    /// Something about how this person is in their call is new; the board says what.
    How(UserId),
    /// This channel's call began, ended or is about something else.
    Call(ChannelId),
    /// What rings for this person, or whom they ring, is new; the database says what.
    Rings(UserId),
    /// Whoever talks from this socket is to go to another call.
    Moved {
        socket: u64,
        from: ChannelId,
        to: ChannelId,
        by: UserId,
    },
}

/// What moderators took from someone in a call, and who did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Limits {
    pub(crate) muted_by: Option<UserId>,
    pub(crate) sound_off_by: Option<UserId>,
}

#[derive(Clone, Copy)]
struct Talker {
    /// The one that said so last: a person is in one call, on one device.
    socket: u64,
    channel: ChannelId,
    since_ms: i64,
    /// Their own microphone and sound; empty until their app says, which an older one never does.
    own: Option<(bool, bool)>,
    limits: Limits,
}

struct Going {
    began_ms: i64,
    about: String,
    /// Since when nobody is in it, because the last connection was lost.
    lost: Option<Instant>,
}

#[derive(Default)]
struct Calls {
    talkers: HashMap<UserId, Talker>,
    going: HashMap<ChannelId, Going>,
    /// Whose connection was lost in a call, when, and since when they were in it.
    lost: HashMap<UserId, (Instant, ChannelId, i64)>,
    /// What people show, and in which call.
    shows: HashMap<UserId, (ChannelId, Shows)>,
}

impl Calls {
    fn has(&self, channel: ChannelId) -> bool {
        self.talkers.values().any(|other| other.channel == channel)
    }

    /// Someone came into `channel`: its call goes on, or a new one begins.
    fn begin(&mut self, channel: ChannelId) {
        let going = self.going.get_mut(&channel);
        match going.filter(|call| call.lost.is_none_or(|at| at.elapsed() < AGAIN)) {
            Some(call) => call.lost = None,
            None => {
                self.going.insert(
                    channel,
                    Going {
                        began_ms: mail::now_ms(),
                        about: String::new(),
                        lost: None,
                    },
                );
            }
        }
    }

    /// Someone left `channel`: with the last one its call is over, unless one may still return.
    fn leave(&mut self, channel: ChannelId) {
        if self.has(channel) {
            return;
        }
        let returns =
            |&(at, place, _): &(Instant, ChannelId, i64)| place == channel && at.elapsed() < AGAIN;
        if self.lost.values().any(returns) {
            if let Some(call) = self.going.get_mut(&channel) {
                call.lost = Some(Instant::now());
            }
        } else {
            self.going.remove(&channel);
        }
    }
}

/// What is stored of a person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Person {
    pub(crate) chosen: ChosenStatus,
    /// What of it others may see (`ChosenStatus::outward`).
    pub(crate) outward: ChosenStatus,
    /// What others may be told, so it stands still while they appear offline.
    pub(crate) last_seen_ms: Option<i64>,
}

/// One connected device, or one that just lost its connection.
#[derive(Debug)]
struct Device {
    user: UserId,
    session: Uuid,
    at: Online,
    /// When it was last touched, if that is known; while it is active that is now.
    touched_ms: Option<i64>,
    /// Its connection is gone.
    lost: bool,
    /// It counts until then.
    until_ms: Option<i64>,
    /// It was in a call as its connection went, which goes on without: that counts until then.
    call_until_ms: Option<i64>,
}

#[derive(Default)]
struct State {
    /// By socket: one person may have the app open on two devices.
    looks: HashMap<u64, Seen>,
    /// Also by socket; a person is as present as on the device where they are most.
    devices: HashMap<u64, Device>,
    calls: Calls,
    people: HashMap<UserId, Person>,
    /// When people were last active on a device that is gone since.
    touched: HashMap<UserId, i64>,
    /// What everyone was told last; absent means offline.
    told: HashMap<UserId, Shown>,
    /// Who everyone was told is offline although a device of theirs may not be.
    hidden: HashSet<UserId>,
    /// Something changed since the last `tick`, or will by `due_ms`.
    dirty: bool,
    due_ms: Option<i64>,
    /// Until when someone missing may only not be back yet.
    settles_ms: Option<i64>,
}

pub(crate) struct Board {
    moves: broadcast::Sender<Move>,
    state: Mutex<State>,
}

impl Board {
    pub(crate) fn new() -> Self {
        Self {
            moves: broadcast::channel(BUFFER).0,
            state: Mutex::default(),
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Move> {
        self.moves.subscribe()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells every socket. Called while the state is locked, so a newcomer's picture and its
    /// subscription agree. No receivers means no one to tell.
    fn say(&self, news: Move) {
        self.moves.send(news).ok();
    }

    /// Takes what is stored of the workspace's people, once, before anyone is let in.
    pub(crate) fn load(&self, people: HashMap<UserId, Person>, now_ms: i64) {
        let mut state = self.state();
        state.people = people;
        // Nobody is here yet to have seen them otherwise.
        state.told = state.everyone(now_ms);
        self.hide(&mut state, now_ms);
        state.settles_ms = Some(now_ms + OFFLINE_AFTER_MS);
        state.dirty = true;
    }

    /// Records where `socket` looks now and tells every socket where its person looks: at
    /// this issue, or, when this device closed one, at whatever their other device shows.
    pub(crate) fn set(&self, socket: u64, seen: Seen) {
        let mut state = self.state();
        if seen.viewing.is_some() {
            state.looks.insert(socket, seen);
        } else {
            state.looks.remove(&socket);
        }
        let told = if seen.viewing.is_some() {
            seen
        } else {
            state.looks_at(seen.user)
        };
        if !state.hidden.contains(&seen.user) {
            self.say(Move::Looks(told));
        }
    }

    /// Records whether the person at `socket`, signed in there as `session`, is at that device. What
    /// the same sign-in said before it lost its connection counts no longer.
    pub(crate) fn set_here(
        &self,
        socket: u64,
        session: Uuid,
        user: UserId,
        here: Here,
        now_ms: i64,
    ) {
        let mut state = self.state();
        let ghosts = state
            .devices
            .extract_if(|&of, d| of == socket || (d.lost && d.session == session));
        let before: Vec<Device> = ghosts.map(|(_, device)| device).collect();
        // Locking or sleeping touches nothing: someone may have left long before.
        let touched_ms = if here.away && here.idle_s == 0 {
            before.iter().filter_map(|d| d.touched(now_ms)).max()
        } else {
            Some(now_ms - i64::from(here.idle_s) * 1000)
        };
        let device = Device {
            user,
            session,
            at: if here.away {
                Online::Away
            } else {
                Online::Active
            },
            touched_ms,
            lost: false,
            until_ms: here.gone_in_s.map(|s| now_ms + i64::from(s) * 1000),
            call_until_ms: before.iter().filter_map(|d| d.call_until_ms).max(),
        };
        state.devices.insert(socket, device);
        state.dirty = true;
    }

    /// What `user` chose here; none when they never did and never left.
    pub(crate) fn known(&self, user: UserId) -> Option<ChosenStatus> {
        self.state().people.get(&user).map(|p| p.chosen.clone())
    }

    /// What of `chosen` others are to see if `user` sets their status to it now.
    pub(crate) fn outward(&self, user: UserId, chosen: &ChosenStatus, now_ms: i64) -> ChosenStatus {
        let before = self.state().people.get(&user).map(|p| p.outward.clone());
        chosen.outward(before.unwrap_or_default(), now_ms)
    }

    /// What `user` set their status to.
    pub(crate) fn chosen(&self, user: UserId) -> ChosenStatus {
        self.known(user).unwrap_or_default()
    }

    /// When others are to believe `user` was last here if they set their status to `chosen` now;
    /// none when that does not change it.
    pub(crate) fn parting(&self, user: UserId, chosen: &ChosenStatus, now_ms: i64) -> Option<i64> {
        self.state().parting(user, chosen, now_ms)
    }

    /// `user` set their status, as stored already.
    pub(crate) fn choose(&self, user: UserId, chosen: ChosenStatus, now_ms: i64) {
        let mut state = self.state();
        let parting = state.parting(user, &chosen, now_ms);
        let person = state.people.entry(user).or_default();
        person.last_seen_ms = parting.or(person.last_seen_ms);
        person.outward = chosen.outward(std::mem::take(&mut person.outward), now_ms);
        person.chosen = chosen;
        state.dirty = true;
        self.say(Move::Chosen(user));
        self.hide(&mut state, now_ms);
    }

    /// Tells what changed since the last time, all at once: call it every half second or so.
    /// Returns whose last device left, and when they were last at one, to be stored.
    pub(crate) fn tick(&self, now_ms: i64) -> Vec<(UserId, i64)> {
        let mut state = self.state();
        if !state.dirty && state.due_ms.is_none_or(|due| now_ms < due) {
            return Vec::new();
        }
        state.dirty = false;
        let left = state.drop_devices(now_ms);
        for (user, person) in &mut state.people {
            if person.next_end().is_none_or(|end| now_ms < end) {
                continue;
            }
            let chosen = person.chosen.clone().at(now_ms);
            let outward = std::mem::take(&mut person.outward).at(now_ms);
            person.outward = chosen.outward(outward, now_ms);
            if chosen != person.chosen {
                person.chosen = chosen;
                self.say(Move::Chosen(*user));
            }
        }
        let now = state.everyone(now_ms);
        let known: BTreeSet<UserId> = state.told.keys().chain(now.keys()).copied().collect();
        let changed: Vec<(UserId, Shown)> = known
            .into_iter()
            .filter(|user| state.told.get(user) != now.get(user))
            .map(|user| (user, now.get(&user).cloned().unwrap_or_default()))
            .collect();
        state.told = now;
        if !changed.is_empty() {
            self.say(Move::Statuses(changed.into()));
        }
        self.hide(&mut state, now_ms);
        if state.settles_ms.is_some_and(|settles| settles <= now_ms) {
            state.settles_ms = None;
            self.say(Move::Settled);
        }
        state.due_ms = state.next_due();
        left
    }

    /// Takes back what others see of whoever appears offline since the last time, and shows it
    /// again of whoever does no more.
    fn hide(&self, state: &mut State, now_ms: i64) {
        let hides =
            |(user, person): (&UserId, &Person)| person.chosen.hidden(now_ms).then_some(*user);
        let hidden: HashSet<UserId> = state.people.iter().filter_map(hides).collect();
        for &user in state.hidden.symmetric_difference(&hidden) {
            self.say(Move::Looks(if hidden.contains(&user) {
                Seen {
                    user,
                    viewing: None,
                }
            } else {
                state.looks_at(user)
            }));
        }
        state.hidden = hidden;
    }

    /// The status of everyone who is not just offline, as everyone was told it last, which is what
    /// the next news changes, and whether whoever is missing is offline: after a start they may
    /// only not be back yet.
    pub(crate) fn statuses(&self) -> (HashMap<UserId, Shown>, bool) {
        let state = self.state();
        let settled = state.settles_ms.is_none();
        let mut everyone = state.told.clone();
        if !settled {
            everyone.retain(|_, shown| shown.presence != Presence::Offline);
        }
        (everyone, settled)
    }

    /// Whose phone stays silent for something new, and who gets no email of it yet.
    pub(crate) fn unrung(&self, now_ms: i64) -> HashSet<UserId> {
        let state = self.state();
        let people = state.people.keys();
        let people = people.chain(state.devices.values().map(|device| &device.user));
        let rings = |user: &UserId| {
            // A connection that is gone tells its person nothing, whatever others still see.
            let devices = state
                .devices_of(*user, now_ms)
                .filter(|device| !device.lost);
            let at = devices.map(|device| device.at).max().unwrap_or_default();
            let person = state.people.get(user).cloned().unwrap_or_default();
            person.chosen.rings_phone(at, now_ms)
        };
        people.filter(|user| !rings(user)).copied().collect()
    }

    /// Whom telling those who are here reaches.
    pub(crate) fn here(&self, now_ms: i64) -> HashSet<UserId> {
        let state = self.state();
        let automatic = ChosenStatus::default();
        let people = state.whereabouts(now_ms).into_iter();
        people
            .filter(|&(user, whereabouts)| {
                let outward = state.people.get(&user).map_or(&automatic, |p| &p.outward);
                outward.is_here(whereabouts, now_ms)
            })
            .map(|(user, _)| user)
            .collect()
    }

    /// Whether others must take `user` for offline.
    pub(crate) fn hides(&self, user: UserId, now_ms: i64) -> bool {
        self.state().hides(user, now_ms)
    }

    /// Tells the others that `user` is typing, unless they appear offline.
    pub(crate) fn types(
        &self,
        user: UserId,
        channel: ChannelId,
        thread: Option<MessageId>,
        now_ms: i64,
    ) {
        if !self.hides(user, now_ms) {
            self.say(Move::Types {
                user,
                channel,
                thread,
            });
        }
    }

    /// Records the voice channel the person at `socket` is in and what moderators took from them
    /// there, or that they left it; what another of their devices said since stays. Returns the
    /// other channel another device was in.
    pub(crate) fn talk(
        &self,
        socket: u64,
        user: UserId,
        place: Option<(ChannelId, Limits)>,
    ) -> Option<ChannelId> {
        let mut state = self.state();
        if let Some(device) = state.devices.get_mut(&socket) {
            device.call_until_ms = None;
        }
        let was = state.calls.talkers.get(&user).copied();
        let Some((channel, limits)) = place else {
            let was = was.filter(|was| was.socket == socket)?;
            self.hang_up(&mut state, user, was.channel);
            return None;
        };
        let lost = state.calls.lost.remove(&user);
        let same = was.filter(|was| was.channel == channel);
        let returned = lost
            .filter(|&(at, place, _)| place == channel && at.elapsed() < AGAIN)
            .map(|(_, _, since_ms)| since_ms);
        let talker = Talker {
            socket,
            channel,
            since_ms: same
                .map(|was| was.since_ms)
                .or(returned)
                .unwrap_or_else(mail::now_ms),
            own: same
                .filter(|was| was.socket == socket)
                .and_then(|was| was.own),
            limits,
        };
        state.calls.talkers.insert(user, talker);
        state.calls.begin(channel);
        if same.is_none() {
            state.dirty = true;
            self.say(Move::Talks(Talk {
                user,
                channel: Some(channel),
            }));
        }
        self.say(Move::How(user));
        self.say(Move::Call(channel));
        let before = was.filter(|was| was.channel != channel)?;
        state.calls.leave(before.channel);
        self.say(Move::Call(before.channel));
        (before.socket != socket).then_some(before.channel)
    }

    fn hang_up(&self, state: &mut State, user: UserId, channel: ChannelId) {
        state.calls.talkers.remove(&user);
        state.calls.shows.remove(&user);
        state.calls.leave(channel);
        state.dirty = true;
        self.say(Move::Talks(Talk {
            user,
            channel: None,
        }));
        self.say(Move::Call(channel));
    }

    /// Takes `user` off the list of `channel`'s call; with `since_ms` only if they were there all
    /// the time since. Whether they were.
    pub(crate) fn take_out(&self, user: UserId, channel: ChannelId, since_ms: Option<i64>) -> bool {
        let mut state = self.state();
        let there = state.calls.talkers.get(&user).is_some_and(|talker| {
            talker.channel == channel && since_ms.is_none_or(|since| since == talker.since_ms)
        });
        if there {
            self.hang_up(&mut state, user, channel);
        }
        there
    }

    /// Records whether the person at `socket` has their own microphone and sound off.
    pub(crate) fn tell(&self, socket: u64, user: UserId, muted: bool, sound_off: bool) {
        let mut state = self.state();
        let own = Some((muted, sound_off));
        if let Some(talker) = state.calls.talkers.get_mut(&user)
            && talker.socket == socket
            && talker.own != own
        {
            talker.own = own;
            self.say(Move::How(user));
        }
    }

    /// Records what moderators took from `user` in `channel`'s call.
    pub(crate) fn limit(&self, user: UserId, channel: ChannelId, limits: Limits) {
        let mut state = self.state();
        if let Some(talker) = state.calls.talkers.get_mut(&user)
            && talker.channel == channel
            && talker.limits != limits
        {
            talker.limits = limits;
            self.say(Move::How(user));
        }
    }

    /// Records what `user` shows in `channel`'s call.
    pub(crate) fn show(&self, user: UserId, channel: ChannelId, shows: Shows) {
        let mut state = self.state();
        let was = state.calls.shows.get(&user).copied();
        if shows.is_empty() {
            // What they show in another call is not over.
            if was.is_none_or(|(place, _)| place != channel) {
                return;
            }
            state.calls.shows.remove(&user);
        } else {
            state.calls.shows.insert(user, (channel, shows));
        }
        if was != Some((channel, shows)) {
            self.say(Move::How(user));
        }
    }

    /// Says what `channel`'s call is about, if there is one.
    pub(crate) fn set_about(&self, channel: ChannelId, about: &str) {
        let mut state = self.state();
        if let Some(call) = state.calls.going.get_mut(&channel)
            && call.lost.is_none()
            && call.about != about
        {
            about.clone_into(&mut call.about);
            self.say(Move::Call(channel));
        }
    }

    /// Asks the app of `user`, who is in the call of `from`, to go to that of `to`. Returns since
    /// when they are there; `None` when their app would not understand.
    pub(crate) fn send_on(
        &self,
        user: UserId,
        (from, to): (ChannelId, ChannelId),
        by: UserId,
    ) -> Option<i64> {
        let state = self.state();
        let talker = state.calls.talkers.get(&user)?;
        if talker.channel != from || talker.own.is_none() {
            return None;
        }
        let moved = Move::Moved {
            socket: talker.socket,
            from,
            to,
            by,
        };
        self.moves.send(moved).ok()?;
        Some(talker.since_ms)
    }

    /// The voice channel `user` is in from `socket`.
    pub(crate) fn talks_at(&self, socket: u64, user: UserId) -> Option<ChannelId> {
        let state = self.state();
        let talker = state.calls.talkers.get(&user)?;
        (talker.socket == socket).then_some(talker.channel)
    }

    /// The voice channel of each person who is in one.
    pub(crate) fn talking(&self) -> HashMap<UserId, Talk> {
        let state = self.state();
        let talkers = state.calls.talkers.iter();
        talkers
            .map(|(&user, talker)| {
                let talk = Talk {
                    user,
                    channel: Some(talker.channel),
                };
                (user, talk)
            })
            .collect()
    }

    /// How everyone is who is in a call.
    pub(crate) fn everyone_in_calls(&self) -> HashMap<UserId, InCall> {
        let users = self.talking().into_keys();
        users
            .filter_map(|user| Some((user, self.in_call(user)?)))
            .collect()
    }

    /// The channels to whose call someone may still return who lost the connection.
    pub(crate) fn awaited(&self) -> HashSet<ChannelId> {
        let state = self.state();
        let lost = state
            .calls
            .lost
            .values()
            .filter(|(at, ..)| at.elapsed() < AGAIN);
        lost.map(|&(_, channel, _)| channel).collect()
    }

    /// Tells every device of `user` how the rings stand.
    pub(crate) fn ring(&self, user: UserId) {
        self.say(Move::Rings(user));
    }

    /// How `user` is in their call, if they are in one.
    pub(crate) fn in_call(&self, user: UserId) -> Option<InCall> {
        let state = self.state();
        let talker = state.calls.talkers.get(&user)?;
        let (muted, sound_off) = talker.own.unwrap_or_default();
        Some(InCall {
            user,
            channel: talker.channel,
            since_ms: talker.since_ms,
            muted,
            sound_off,
            muted_by: talker.limits.muted_by,
            sound_off_by: talker.limits.sound_off_by,
            shows: (state.calls.shows.get(&user))
                .filter(|(channel, _)| *channel == talker.channel)
                .map_or_default(|&(_, shows)| shows),
        })
    }

    /// The calls that go on now, or `only` one channel's.
    pub(crate) fn calls(&self, only: Option<ChannelId>) -> Vec<CallNow> {
        let state = self.state();
        let going = state.calls.going.iter();
        going
            .filter(|&(&channel, call)| {
                call.lost.is_none() && only.is_none_or(|only| only == channel)
            })
            .map(|(&channel, call)| CallNow {
                channel,
                began_ms: Some(call.began_ms),
                about: call.about.clone(),
            })
            .collect()
    }

    /// A closed socket stops looking and talking. Its person still counts as there for a while: it
    /// may be back at once.
    pub(crate) fn leave(&self, socket: u64, user: UserId, now_ms: i64) {
        let talked = self.lose(socket, user);
        let looked = {
            let mut state = self.state();
            if let Some(device) = state.devices.get_mut(&socket) {
                let until = now_ms + OFFLINE_AFTER_MS;
                device.touched_ms = device.touched(now_ms);
                device.lost = true;
                device.until_ms = Some(device.until_ms.map_or(until, |own| own.min(until)));
                let call = talked.then_some(until);
                device.call_until_ms = device.call_until_ms.max(call);
                state.dirty = true;
            }
            state.looks.contains_key(&socket)
        };
        if looked {
            self.set(
                socket,
                Seen {
                    user,
                    viewing: None,
                },
            );
        }
    }

    /// The connection of someone in a call is gone; for a while they count as there when they return.
    /// Whether they were in one.
    fn lose(&self, socket: u64, user: UserId) -> bool {
        let mut state = self.state();
        if let Some(talker) = state.calls.talkers.get(&user).copied()
            && talker.socket == socket
        {
            let lost = (Instant::now(), talker.channel, talker.since_ms);
            state.calls.lost.insert(user, lost);
            self.hang_up(&mut state, user, talker.channel);
            return true;
        }
        false
    }

    /// Where each person looking at something looks now, one entry per person.
    pub(crate) fn current(&self) -> HashMap<UserId, Seen> {
        let state = self.state();
        let seen = state.looks.values();
        seen.filter(|seen| !state.hidden.contains(&seen.user))
            .map(|seen| (seen.user, *seen))
            .collect()
    }

    /// When everyone who is here was last at a device, to be stored as the server stops.
    pub(crate) fn present(&self, now_ms: i64) -> Vec<(UserId, i64)> {
        let state = self.state();
        let users: HashSet<UserId> = state.devices.values().map(|d| d.user).collect();
        let users = users.into_iter().filter(|&user| !state.hides(user, now_ms));
        users
            .filter_map(|user| Some((user, state.last_touch(user, now_ms)?)))
            .collect()
    }
}

impl Person {
    /// When the next part of it is over.
    fn next_end(&self) -> Option<i64> {
        let ends = [self.chosen.next_end(), self.outward.next_end()];
        ends.into_iter().flatten().min()
    }
}

impl Device {
    fn touched(&self, now_ms: i64) -> Option<i64> {
        if self.at == Online::Active && !self.lost {
            Some(now_ms)
        } else {
            self.touched_ms
        }
    }
}

impl State {
    fn devices_of(&self, user: UserId, now_ms: i64) -> impl Iterator<Item = &Device> {
        let devices = self.devices.values().filter(move |d| d.user == user);
        devices.filter(move |device| device.until_ms.is_none_or(|until| now_ms < until))
    }

    fn hides(&self, user: UserId, now_ms: i64) -> bool {
        let person = self.people.get(&user);
        person.is_some_and(|person| person.chosen.hidden(now_ms))
    }

    fn looks_at(&self, user: UserId) -> Seen {
        let mut looks = self.looks.values().copied();
        looks.find(|seen| seen.user == user).unwrap_or(Seen {
            user,
            viewing: None,
        })
    }

    /// When `user` was last at any device; none when they were at none.
    fn last_touch(&self, user: UserId, now_ms: i64) -> Option<i64> {
        let devices = self.devices.values().filter(|device| device.user == user);
        let here = devices.filter_map(|device| device.touched(now_ms)).max();
        here.max(self.touched.get(&user).copied())
    }

    fn parting(&self, user: UserId, chosen: &ChosenStatus, now_ms: i64) -> Option<i64> {
        let hides_now = chosen.hidden(now_ms) && !self.hides(user, now_ms);
        let here = hides_now && self.devices_of(user, now_ms).next().is_some();
        here.then(|| self.last_touch(user, now_ms)).flatten()
    }

    /// Forgets the devices whose time is up. Returns whose last one that was and when they were last
    /// at one, unless they appeared offline all along.
    fn drop_devices(&mut self, now_ms: i64) -> Vec<(UserId, i64)> {
        let over =
            |_: &u64, device: &mut Device| device.until_ms.is_some_and(|until| until <= now_ms);
        let gone: Vec<Device> = self
            .devices
            .extract_if(over)
            .map(|(_, device)| device)
            .collect();
        for device in self.devices.values_mut() {
            device.call_until_ms = device.call_until_ms.filter(|&until| now_ms < until);
        }
        // Several of one person can go at once, who left once and is told of once.
        let users: BTreeSet<UserId> = gone.iter().map(|device| device.user).collect();
        for device in gone {
            if let Some(at) = device.touched(now_ms) {
                let touched = self.touched.entry(device.user).or_insert(at);
                *touched = at.max(*touched);
            }
        }
        let mut left = Vec::new();
        for user in users {
            if self.devices.values().any(|other| other.user == user) {
                continue;
            }
            if let Some(last) = self.touched.remove(&user)
                && !self.hides(user, now_ms)
            {
                self.people.entry(user).or_default().last_seen_ms = Some(last);
                left.push((user, last));
            }
        }
        left
    }

    /// What the devices say of everyone who is there or known.
    fn whereabouts(&self, now_ms: i64) -> HashMap<UserId, Whereabouts> {
        let mut seen: HashMap<UserId, Whereabouts> = HashMap::new();
        for (&user, person) in &self.people {
            seen.entry(user).or_default().last_seen_ms = person.last_seen_ms;
        }
        for device in self.devices.values() {
            if device.until_ms.is_none_or(|until| now_ms < until) {
                let whereabouts = seen.entry(device.user).or_default();
                whereabouts.at = whereabouts.at.max(device.at);
                whereabouts.in_call |= device.call_until_ms.is_some_and(|until| now_ms < until);
            }
        }
        for &user in self.calls.talkers.keys() {
            seen.entry(user).or_default().in_call = true;
        }
        seen
    }

    /// What others are told of everyone who is not simply offline.
    fn everyone(&self, now_ms: i64) -> HashMap<UserId, Shown> {
        let automatic = ChosenStatus::default();
        let everyone = self.whereabouts(now_ms).into_iter();
        let everyone = everyone.map(|(user, whereabouts)| {
            let person = self.people.get(&user);
            let outward = person.map_or(&automatic, |person| &person.outward);
            (user, outward.shown(whereabouts, now_ms))
        });
        everyone
            .filter(|(_, shown)| *shown != Shown::default())
            .collect()
    }

    /// When something changes by itself next.
    fn next_due(&self) -> Option<i64> {
        let devices = self.devices.values();
        let devices = devices.flat_map(|device| [device.until_ms, device.call_until_ms]);
        let ends = self.people.values().map(Person::next_end);
        devices.chain(ends).chain([self.settles_ms]).flatten().min()
    }
}

#[cfg(test)]
mod tests;
