//! One call, from joining to leaving.
use std::{collections::HashMap, time::Duration};

use domain::UserId;
use livekit::{
    DisconnectReason,
    options::AudioEncoding,
    prelude::{
        LocalAudioTrack, LocalTrack, Participant, RemoteTrackPublication, Room, RoomEvent,
        RoomOptions, TrackKind, TrackPublishOptions, TrackSid, TrackSource,
    },
};
use protocol::VoicePass;
use tokio::{
    sync::{mpsc::UnboundedReceiver, watch},
    time::{MissedTickBehavior, interval, timeout},
};
use uuid::Uuid;

use crate::{End, Microphone, Setup, Stage, State, sound::Sound};

/// Where a network blocks calls, joining would go on for more than a minute without an error.
const JOIN_LIMIT: Duration = Duration::from_secs(20);
const LEAVE_LIMIT: Duration = Duration::from_secs(3);
/// How often the devices and the voices of the others are looked at.
const LOOK: Duration = Duration::from_secs(2);
/// Looks without somebody's voice before it is asked for again, and without the own microphone
/// before that is told: it starts a moment after its voice is sent.
const PATIENCE: u8 = 3;
/// Clear speech; the double sending that `LiveKit` does by default is off.
const BITRATE: u64 = 32_000;

type Events = UnboundedReceiver<RoomEvent>;

/// Runs a call until it ends; `None` when this person left it, by dropping the other end of
/// `setup`.
pub(crate) async fn run(
    pass: &VoicePass,
    mut setup: watch::Receiver<Setup>,
    state: &watch::Sender<State>,
    sound: Sound,
) -> Option<End> {
    let joining = Talk::join(pass, setup.clone(), state, sound);
    let (mut talk, mut events) = tokio::select! {
        joined = joining => match joined {
            Ok(joined) => joined,
            Err(end) => return Some(end),
        },
        () = gone(&mut setup) => return None,
    };
    let mut look = interval(LOOK);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let end = loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => {
                    if let Some(end) = talk.hear(event) {
                        break Some(end);
                    }
                }
                None => break Some(End::Lost),
            },
            changed = setup.changed() => {
                if changed.is_err() {
                    break None;
                }
                talk.apply().await;
            }
            _ = look.tick() => talk.look().await,
        }
    };
    // Closing takes a while, in which nobody may be heard.
    if let Some(voice) = &talk.voice {
        voice.mute();
    }
    // Leaving must not wait for a network that is gone.
    let _ = timeout(LEAVE_LIMIT, talk.room.close()).await;
    end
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
    missing: Missing,
    stopped: Stopped,
}

impl<'a> Talk<'a> {
    async fn join(
        pass: &VoicePass,
        setup: watch::Receiver<Setup>,
        state: &'a watch::Sender<State>,
        mut sound: Sound,
    ) -> Result<(Self, Events), End> {
        sound.follow(&setup.borrow());
        let options = RoomOptions::default();
        let joining = Room::connect(&pass.url, pass.pass.expose(), options);
        let (room, events) = match timeout(JOIN_LIMIT, joining).await {
            Ok(Ok(joined)) => joined,
            Ok(Err(_)) => return Err(End::Unreachable),
            Err(_) => return Err(End::Blocked),
        };
        let mut talk = Self {
            room,
            sound,
            setup,
            state,
            voice: None,
            missing: Missing::default(),
            stopped: Stopped::default(),
        };
        talk.apply().await;
        talk.state.send_modify(|state| state.stage = Stage::In);
        Ok((talk, events))
    }

    /// Makes the call as the setup says now.
    async fn apply(&mut self) {
        let setup = self.setup.borrow_and_update().clone();
        self.sound.follow(&setup);
        for publication in self.voices() {
            publication.set_enabled(!setup.deaf);
        }
        match &self.voice {
            Some(voice) if setup.silent() => voice.mute(),
            Some(voice) => voice.unmute(),
            None if setup.speak && self.sound.has_microphone() => {
                self.speak(setup.silent()).await;
            }
            None => {}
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
            red: false,
            ..TrackPublishOptions::default()
        };
        let sent = self.room.local_participant();
        let sent = sent.publish_track(LocalTrack::Audio(voice.clone()), options);
        tokio::pin!(sent);
        loop {
            tokio::select! {
                sent = &mut sent => {
                    // Without success the next look tries again.
                    if sent.is_ok() {
                        self.voice = Some(voice);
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
        for publication in self.voices() {
            // A voice that was never sent is not missing.
            let heard = publication.is_muted() || publication.track().is_some();
            if let Some(subscribed) = self.missing.next(publication.sid(), heard) {
                publication.set_subscribed(subscribed);
            }
        }
    }

    fn voices(&self) -> Vec<RemoteTrackPublication> {
        let people = self.room.remote_participants();
        people
            .values()
            .flat_map(|person| person.track_publications().into_values())
            .filter(|publication| publication.kind() == TrackKind::Audio)
            .collect()
    }

    /// Takes in what happened; `Some` when that ended the call.
    fn hear(&mut self, event: RoomEvent) -> Option<End> {
        match event {
            RoomEvent::ActiveSpeakersChanged { speakers } => {
                // They come by loudness, which changes all the time.
                let mut speaking: Vec<UserId> = speakers.iter().filter_map(person).collect();
                speaking.sort_unstable();
                self.state.send_if_modified(|state| {
                    let changed = state.speaking != speaking;
                    state.speaking = speaking;
                    changed
                });
            }
            RoomEvent::TrackSubscribed { publication, .. } => {
                publication.set_enabled(!self.setup.borrow().deaf);
            }
            RoomEvent::Reconnecting => self.state.send_modify(|state| {
                state.stage = Stage::Reconnecting;
                state.speaking.clear();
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
    let id = Uuid::parse_str(participant.identity().as_str()).ok()?;
    Some(UserId::from_uuid(id))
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
