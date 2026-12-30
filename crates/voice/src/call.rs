//! One call, from joining to leaving.
use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

use domain::UserId;
use livekit::{
    DisconnectReason,
    options::AudioEncoding,
    prelude::{
        ConnectionQuality, LocalAudioTrack, LocalTrack, Participant, RemoteTrack,
        RemoteTrackPublication, Room, RoomEvent, RoomOptions, RoomResult, TrackKind,
        TrackPublishOptions, TrackSid, TrackSource,
    },
    webrtc::stats::RtcStats,
};
use protocol::VoicePass;
use tokio::{
    sync::{mpsc::UnboundedReceiver, watch},
    time::{MissedTickBehavior, interval, timeout},
};
use uuid::Uuid;

use crate::{
    Connection, End, Microphone, Pictures, Setup, Stage, State, check::Line, sound::Sound,
};

mod shows;

use shows::{News, Shows};

/// Where a network blocks calls, joining would go on for more than a minute without an error.
const JOIN_LIMIT: Duration = Duration::from_secs(20);
const LEAVE_LIMIT: Duration = Duration::from_secs(3);
const READY_LIMIT: Duration = Duration::from_secs(5);
const STATS_LIMIT: Duration = Duration::from_millis(500);
/// How often the devices and the voices of the others are looked at.
const LOOK: Duration = Duration::from_secs(2);
/// Looks without somebody's voice before it is asked for again, and without the own microphone
/// before that is told: it starts a moment after its voice is sent.
const PATIENCE: u8 = 3;
/// Speech as clear as Opus makes it for one microphone. Every packet carries the one before it once
/// more, so that a bad connection does not crackle; next to a screen that costs nothing.
const BITRATE: u64 = 48_000;

type Events = UnboundedReceiver<RoomEvent>;

/// Runs a call until it ends; `None` when this person left it, by dropping the other end of
/// `setup`.
pub(crate) async fn run(
    pass: &VoicePass,
    mut setup: watch::Receiver<Setup>,
    state: &watch::Sender<State>,
    mut sound: Sound,
    pictures: Pictures,
) -> Option<End> {
    // They left while the call before this one still ended.
    if setup.has_changed().is_err() {
        return None;
    }
    sound.follow(&setup.borrow());
    let joining = timeout(JOIN_LIMIT, connect(pass));
    tokio::pin!(joining);
    let mut leaving = setup.clone();
    let joined = tokio::select! {
        joined = &mut joining => joined,
        () = gone(&mut leaving) => {
            // The server may have let them in already. Without a goodbye the others would see
            // them for seconds.
            if let Ok(Ok(Ok((room, _)))) = timeout(LEAVE_LIMIT, joining).await {
                close(&room).await;
            }
            return None;
        }
    };
    let (room, events) = match joined {
        Ok(Ok(joined)) => joined,
        Ok(Err(_)) => return Some(End::Unreachable),
        Err(_) => return Some(End::Blocked),
    };
    state.send_modify(|state| state.stage = Stage::In);
    let (shows, news) = Shows::new(pictures);
    let mut talk = Talk::new(room, sound, setup.clone(), state, shows);
    let end = tokio::select! {
        // First, so that a microphone on its way into the call is muted before all else.
        biased;
        end = talk.stay(events, news) => end,
        // Leaving waits for nothing that is still on its way.
        () = gone(&mut setup) => None,
    };
    talk.shows.stop();
    // Closing takes a while, in which nobody may be heard.
    if let Some(voice) = &talk.voice {
        voice.mute();
    }
    close(&talk.room).await;
    end
}

async fn connect(pass: &VoicePass) -> RoomResult<(Room, Events)> {
    // Sizes that nobody takes are not packed.
    let mut options = RoomOptions::default();
    options.dynacast = true;
    Room::connect(&pass.url, pass.pass.expose(), options).await
}

/// Leaving must not wait for a network that is gone.
async fn close(room: &Room) {
    let _ = timeout(LEAVE_LIMIT, room.close()).await;
}

/// Ends when this person left.
pub(crate) async fn gone(setup: &mut watch::Receiver<Setup>) {
    while setup.changed().await.is_ok() {}
}

struct Talk<'a> {
    room: Room,
    sound: Sound,
    setup: watch::Receiver<Setup>,
    state: &'a watch::Sender<State>,
    /// This person's voice, once a microphone was there to send it.
    voice: Option<LocalAudioTrack>,
    /// Keeps the microphone running for the talk key.
    ready: Option<Line>,
    missing: Missing,
    stopped: Stopped,
    lost: Lost,
    shows: Shows,
}

impl<'a> Talk<'a> {
    fn new(
        room: Room,
        sound: Sound,
        setup: watch::Receiver<Setup>,
        state: &'a watch::Sender<State>,
        shows: Shows,
    ) -> Self {
        Self {
            room,
            sound,
            setup,
            state,
            voice: None,
            ready: None,
            missing: Missing::default(),
            stopped: Stopped::default(),
            lost: Lost::default(),
            shows,
        }
    }

    /// Stays in the call until something ends it.
    async fn stay(&mut self, mut events: Events, mut news: UnboundedReceiver<News>) -> Option<End> {
        self.apply().await;
        let mut look = interval(LOOK);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => {
                        if let Some(end) = self.hear(event) {
                            return Some(end);
                        }
                    }
                    None => return Some(End::Lost),
                },
                changed = self.setup.changed() => {
                    if changed.is_err() {
                        return None;
                    }
                    self.apply().await;
                }
                Some(news) = news.recv() => self.shows.hear(news, self.state),
                _ = look.tick() => self.look().await,
            }
        }
    }

    /// Makes the call as the setup says now.
    async fn apply(&mut self) {
        let setup = self.setup.borrow_and_update().clone();
        // First, because a talk key is waited for.
        match &self.voice {
            Some(voice) if setup.silent() => voice.mute(),
            Some(voice) => voice.unmute(),
            None => {}
        }
        self.sound.follow(&setup);
        // Before the microphone: sharing that ends must not wait for it.
        self.shows.follow(&self.room, &setup, self.state);
        self.shows.watch(&self.room, &setup, self.state);
        for (person, publication) in self.voices() {
            play(&publication, person, &setup);
        }
        if self.voice.is_none() && setup.speak && self.sound.has_microphone() {
            self.speak(setup.silent()).await;
        }
        if !setup.ready() {
            self.ready = None;
        } else if self.ready.is_none() && self.voice.is_some() {
            let running = LocalAudioTrack::create_audio_track("ready", self.sound.source());
            // Without it the key works as well, only slower.
            self.ready = tokio::select! {
                line = timeout(READY_LIMIT, Line::open(&running)) => line.ok().and_then(Result::ok),
                // What changed counts now, the key itself first of all.
                _ = self.setup.changed() => {
                    self.setup.mark_changed();
                    None
                }
            };
        }
    }

    /// Sends the microphone. That waits for a connection that is coming back, so muting and
    /// leaving count meanwhile.
    async fn speak(&mut self, silent: bool) {
        let voice = LocalAudioTrack::create_audio_track("microphone", self.sound.source());
        // Before anyone can hear it: who joins muted is never heard, not even for a moment.
        if silent {
            voice.mute();
        }
        let options = TrackPublishOptions {
            source: TrackSource::Microphone,
            audio_encoding: Some(AudioEncoding {
                max_bitrate: BITRATE,
            }),
            red: true,
            ..TrackPublishOptions::default()
        };
        let sent = self.room.local_participant();
        let sent = sent.publish_track(LocalTrack::Audio(voice.clone()), options);
        tokio::pin!(sent);
        let mut more = false;
        loop {
            tokio::select! {
                sent = &mut sent => {
                    // Without success the next look tries again.
                    if sent.is_ok() {
                        self.voice = Some(voice);
                    }
                    if more {
                        // The rest of what changed.
                        self.setup.mark_changed();
                    }
                    return;
                }
                changed = self.setup.changed() => {
                    if changed.is_err() {
                        return voice.mute();
                    }
                    if self.setup.borrow_and_update().silent() {
                        voice.mute();
                    } else {
                        voice.unmute();
                    }
                    more = true;
                }
            }
        }
    }

    fn look_at_microphone(&mut self) {
        let (speak, silent) = {
            let setup = self.setup.borrow();
            (setup.speak, setup.silent())
        };
        let wanted = self.voice.is_some() && !silent;
        let refused = self.stopped.look(wanted, self.sound.records());
        let microphone = if !speak {
            Microphone::Fine
        } else if !self.sound.has_microphone() {
            Microphone::Missing
        } else if refused {
            Microphone::Refused
        } else {
            Microphone::Fine
        };
        self.state.send_if_modified(|state| {
            let changed = state.microphone != microphone;
            state.microphone = microphone;
            changed
        });
    }

    async fn look(&mut self) {
        self.apply().await;
        self.look_at_microphone();
        self.look_at_connection().await;
        for (_, publication) in self.voices() {
            // A voice that was never sent is not missing.
            let heard = publication.is_muted() || publication.track().is_some();
            if let Some(subscribed) = self.missing.next(publication.sid(), heard) {
                publication.set_subscribed(subscribed);
            }
        }
    }

    async fn look_at_connection(&mut self) {
        // A connection that is gone has no numbers, and must not hold up the call.
        let stats = tokio::select! {
            stats = timeout(STATS_LIMIT, self.room.get_stats()) => stats,
            // Muting waits for no numbers.
            _ = self.setup.changed() => return self.setup.mark_changed(),
        };
        let Ok(Ok(stats)) = stats else {
            return;
        };
        let mut delay = None;
        let (mut came, mut missed) = (0, 0);
        for stat in stats.subscriber_stats.iter().chain(&stats.publisher_stats) {
            match stat {
                RtcStats::CandidatePair(pair) if pair.candidate_pair.nominated => {
                    let seconds = pair.candidate_pair.current_round_trip_time;
                    let took = Duration::try_from_secs_f64(seconds).unwrap_or_default();
                    delay = delay.max(Some(u16::try_from(took.as_millis()).unwrap_or(u16::MAX)));
                }
                RtcStats::InboundRtp(voice) => {
                    came += voice.received.packets_received;
                    missed += u64::try_from(voice.received.packets_lost).unwrap_or(0);
                }
                _ => {}
            }
        }
        let loss = self.lost.look(came, missed);
        let connection = delay.map(|delay| Connection { delay, loss });
        self.state.send_if_modified(|state| {
            let changed = state.connection != connection;
            state.connection = connection;
            changed
        });
    }

    fn voices(&self) -> Vec<(Option<UserId>, RemoteTrackPublication)> {
        let people = self.room.remote_participants();
        people
            .values()
            .flat_map(|somebody| {
                let who = id(somebody.identity().as_str());
                let sent = somebody.track_publications().into_values();
                sent.map(move |publication| (who, publication))
            })
            .filter(|(_, publication)| publication.kind() == TrackKind::Audio)
            .collect()
    }

    /// Takes in what happened; `Some` when that ended the call.
    fn hear(&mut self, event: RoomEvent) -> Option<End> {
        match event {
            RoomEvent::ActiveSpeakersChanged { speakers } => {
                let speaking: BTreeMap<_, _> = speakers
                    .iter()
                    .filter_map(|who| Some((person(who)?, loudness(who.audio_level()))))
                    .collect();
                self.state.send_if_modified(|state| {
                    let changed = state.speaking != speaking;
                    state.speaking = speaking;
                    changed
                });
            }
            RoomEvent::TrackSubscribed {
                track,
                publication,
                participant,
            } => {
                let who = id(participant.identity().as_str());
                let setup = self.setup.borrow();
                match (track, who) {
                    (RemoteTrack::Video(track), Some(who)) => {
                        self.shows.arrived(who, &publication, &track, &setup);
                    }
                    _ => play(&publication, who, &setup),
                }
            }
            RoomEvent::TrackPublished { .. }
            | RoomEvent::TrackUnpublished { .. }
            | RoomEvent::TrackMuted { .. }
            | RoomEvent::TrackUnmuted { .. } => {
                (self.shows).watch(&self.room, &self.setup.borrow(), self.state);
            }
            RoomEvent::ConnectionQualityChanged {
                quality,
                participant,
            } => {
                let bad = matches!(quality, ConnectionQuality::Poor | ConnectionQuality::Lost);
                if let Some(who) = person(&participant) {
                    self.state.send_if_modified(|state| {
                        if bad {
                            state.weak.insert(who)
                        } else {
                            state.weak.remove(&who)
                        }
                    });
                }
            }
            RoomEvent::ParticipantDisconnected(somebody) => {
                if let Some(who) = id(somebody.identity().as_str()) {
                    self.state.send_if_modified(|state| state.weak.remove(&who));
                }
                (self.shows).watch(&self.room, &self.setup.borrow(), self.state);
            }
            RoomEvent::Reconnecting => self.state.send_modify(|state| {
                state.stage = Stage::Reconnecting;
                state.speaking.clear();
                state.connection = None;
            }),
            RoomEvent::Reconnected => {
                self.state.send_modify(|state| state.stage = Stage::In);
            }
            RoomEvent::Disconnected { reason } => return Some(end(reason)),
            _ => {}
        }
        None
    }
}

/// The server names everyone in a call by their id.
fn person(participant: &Participant) -> Option<UserId> {
    id(participant.identity().as_str())
}

fn id(identity: &str) -> Option<UserId> {
    Uuid::parse_str(identity).ok().map(UserId::from_uuid)
}

/// Plays somebody's voice, or what their screen plays, as the setup says.
fn play(voice: &RemoteTrackPublication, who: Option<UserId>, setup: &Setup) {
    let volume = setup.volume(who);
    let quiet = voice.source() == TrackSource::ScreenshareAudio
        && who.is_some_and(|who| setup.quiet_screens.contains(&who));
    voice.set_enabled(!setup.deaf && !quiet && volume > 0);
    if let Some(RemoteTrack::Audio(track)) = voice.track() {
        track.rtc_track().set_volume(f64::from(volume) / 100.);
    }
}

/// `level` as the server measures it, 0 to 1, in the three steps that are shown.
fn loudness(level: f32) -> u8 {
    match level {
        ..0.05 => 1,
        0.05..0.2 => 2,
        _ => 3,
    }
}

/// How much of the voices got lost, from what has come and what was lost in the whole call.
#[derive(Default)]
struct Lost {
    came: u64,
    lost: u64,
}

impl Lost {
    /// Percent since the last look. Who leaves takes their numbers along, so they can fall.
    fn look(&mut self, came: u64, lost: u64) -> u8 {
        let new = lost.saturating_sub(self.lost);
        let all = came.saturating_sub(self.came) + new;
        *self = Self { came, lost };
        u8::try_from((new * 100).checked_div(all).unwrap_or(0)).unwrap_or(100)
    }
}

fn end(reason: DisconnectReason) -> End {
    match reason {
        DisconnectReason::DuplicateIdentity => End::Elsewhere,
        DisconnectReason::ParticipantRemoved | DisconnectReason::RoomDeleted => End::TakenOut,
        _ => End::Lost,
    }
}

/// Looks in a row that found the microphone not running although it should.
#[derive(Default)]
struct Stopped(u8);

impl Stopped {
    /// Whether the computer does not let the microphone run. It is not `wanted` while this
    /// person is muted: it is off then, which says nothing.
    fn look(&mut self, wanted: bool, runs: bool) -> bool {
        self.0 = if wanted && !runs {
            self.0.saturating_add(1)
        } else {
            0
        };
        self.0 >= PATIENCE
    }
}

/// Voices that are there but do not arrive. When two people join at the same moment, one of them
/// sometimes never hears the other; asking again brings the voice.
#[derive(Default)]
struct Missing(HashMap<TrackSid, u8>);

impl Missing {
    /// `Some(false)` to stop asking for the voice and, one look later, `Some(true)` to ask again.
    fn next(&mut self, voice: TrackSid, heard: bool) -> Option<bool> {
        if heard {
            self.0.remove(&voice);
            return None;
        }
        let looks = self.0.entry(voice).or_default();
        if *looks > PATIENCE {
            *looks = 0;
            return Some(true);
        }
        *looks += 1;
        (*looks > PATIENCE).then_some(false)
    }
}

#[cfg(test)]
mod tests;
