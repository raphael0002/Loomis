//! What is shown in a call: the screens and cameras of the others that are watched, and what this
//! person shows.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use domain::{Show, UserId};
use livekit::{
    options::{AudioEncoding, VideoCodec, VideoEncoding, VideoPreset},
    prelude::{
        LocalAudioTrack, LocalParticipant, LocalTrack, LocalVideoTrack, RemoteTrackPublication,
        RemoteVideoTrack, Room, TrackDimension, TrackKind, TrackPublishOptions, TrackSid,
        TrackSource,
    },
    webrtc::{
        audio_source::{AudioSourceOptions, RtcAudioSource, native::NativeAudioSource},
        rtp_parameters::DegradationPreference,
        video_source::{RtcVideoSource, VideoResolution, native::NativeVideoSource},
        video_stream::native::NativeVideoStream,
    },
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::AbortHandle,
};

use super::id;
use crate::{
    Camera, Film, NotShown, Setup, Share, Showing, Size, Source, State,
    film::{Feed, Frame, Pictures, camera, screen, sound},
};

/// Bits a second for what a screen plays: music in stereo.
const SOUND_BITRATE: u64 = 128_000;

/// How something this person shows went on, told by what sends it.
pub(super) type News = (Arc<Feed>, Showing);

pub(super) struct Shows {
    pictures: Pictures,
    /// Takes the pictures of each film that is watched.
    readers: HashMap<Film, Reader>,
    screen: Option<Own<Share>>,
    camera: Option<Own<Camera>>,
    /// What the shared screen plays.
    sound: Option<OwnSound>,
    news: mpsc::UnboundedSender<News>,
    /// How many were sent, to tell one from the next.
    count: u32,
}

struct Reader {
    track: TrackSid,
    size: Size,
    task: AbortHandle,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Something this person shows. Dropping it ends it at once.
struct Own<W> {
    wanted: W,
    feed: Arc<Feed>,
    /// Closed to take it out of the call.
    _on: oneshot::Sender<()>,
}

impl<W> Drop for Own<W> {
    fn drop(&mut self) {
        self.feed.stop();
    }
}

struct OwnSound {
    source: Source,
    _listening: sound::Listening,
    /// Closed to take it out of the call.
    _on: oneshot::Sender<()>,
}

impl Shows {
    pub(super) fn new(pictures: Pictures) -> (Self, mpsc::UnboundedReceiver<News>) {
        let (news, told) = mpsc::unbounded_channel();
        let shows = Self {
            pictures,
            readers: HashMap::new(),
            screen: None,
            camera: None,
            sound: None,
            news,
            count: 0,
        };
        (shows, told)
    }

    /// Shows what the setup says and nothing else.
    pub(super) fn follow(&mut self, room: &Room, setup: &Setup, state: &watch::Sender<State>) {
        let me = id(room.local_participant().identity().as_str());
        let pictures = self.pictures.clone();
        let mirror = |show| me.map(|who| (Film { who, show }, pictures.clone()));
        if let (Some(own), Some(share)) = (&mut self.screen, setup.screen)
            && own.wanted.style == share.style
            && !own.feed.is_stopped()
        {
            // The others go on watching while something else comes into the picture.
            if own.wanted != share {
                own.wanted = share;
                screen::start(share.source, share.style, &own.feed);
            }
        } else if self.screen.as_ref().map(|own| own.wanted) != setup.screen {
            // The one before has to be over first: two would not fit.
            self.screen = None;
            self.screen = setup.screen.map(|share| {
                let (feed, ended) = Feed::new(mirror(Show::Screen));
                screen::start(share.source, share.style, &feed);
                self.send(room, Show::Screen, share, (feed, ended))
            });
            let turn = setup.screen.map(|share| share.turn);
            tell(state, Show::Screen, turn, now(turn.is_some()));
        }
        let loud = setup.screen.filter(|share| share.sound);
        let loud = loud.map(|share| share.source);
        if self.sound.as_ref().map(|own| own.source) != loud {
            self.sound = None;
            self.sound = loud.map(|source| self.send_sound(room, source));
        }
        if self.camera.as_ref().map(|own| &own.wanted) != setup.camera.as_ref() {
            self.camera = None;
            self.camera = setup.camera.clone().map(|wanted| {
                let (feed, ended) = Feed::new(mirror(Show::Camera));
                camera::start(wanted.device.clone(), &feed);
                self.send(room, Show::Camera, wanted, (feed, ended))
            });
            let turn = setup.camera.as_ref().map(|camera| camera.turn);
            tell(state, Show::Camera, turn, now(turn.is_some()));
        }
    }

    /// Sends what `feed` gets into the call.
    fn send<W>(
        &mut self,
        room: &Room,
        show: Show,
        wanted: W,
        (feed, ended): (Arc<Feed>, watch::Receiver<Option<NotShown>>),
    ) -> Own<W>
    where
        W: Sent,
    {
        self.count += 1;
        let (on, over) = oneshot::channel();
        let sending = Sending {
            to: room.local_participant(),
            name: format!("{show:?} {}", self.count),
            text: wanted.is_text(),
            options: wanted.options(),
            feed: feed.clone(),
            news: self.news.clone(),
        };
        tokio::spawn(sending.run(ended, over));
        Own {
            wanted,
            feed,
            _on: on,
        }
    }

    /// Sends what `source` plays into the call, as it is: none of what makes a voice clearer.
    fn send_sound(&mut self, room: &Room, source: Source) -> OwnSound {
        self.count += 1;
        let as_it_is = AudioSourceOptions {
            echo_cancellation: false,
            noise_suppression: false,
            auto_gain_control: false,
        };
        let out = NativeAudioSource::new(as_it_is, sound::RATE, sound::CHANNELS, 0);
        let listening = sound::start(source, out.clone());
        let (on, over) = oneshot::channel::<()>();
        let (to, name) = (room.local_participant(), format!("Sound {}", self.count));
        tokio::spawn(async move {
            let track = LocalAudioTrack::create_audio_track(&name, RtcAudioSource::Native(out));
            let options = TrackPublishOptions {
                source: TrackSource::ScreenshareAudio,
                audio_encoding: Some(AudioEncoding {
                    max_bitrate: SOUND_BITRATE,
                }),
                dtx: false,
                red: false,
                ..TrackPublishOptions::default()
            };
            // Without it the pictures go on in silence.
            let sent = to.publish_track(LocalTrack::Audio(track), options);
            if Box::pin(sent).await.is_ok() {
                // Closed, never sent.
                let _ = over.await;
                take_out(&to, &name).await;
            }
        });
        OwnSound {
            source,
            _listening: listening,
            _on: on,
        }
    }

    /// Takes in what was told, unless it is about one that is over.
    pub(super) fn hear(&self, (feed, how): News, state: &watch::Sender<State>) {
        if let Some(own) = &self.screen
            && Arc::ptr_eq(&own.feed, &feed)
        {
            tell(state, Show::Screen, Some(own.wanted.turn), how);
        } else if let Some(own) = &self.camera
            && Arc::ptr_eq(&own.feed, &feed)
        {
            tell(state, Show::Camera, Some(own.wanted.turn), how);
        }
    }

    /// Ends what this person shows, before the call is over: that takes a while.
    pub(super) fn stop(&mut self) {
        (self.screen, self.camera, self.sound) = (None, None, None);
    }

    /// Asks for the films that are watched and for no others, and tells what there is.
    pub(super) fn watch(&mut self, room: &Room, setup: &Setup, state: &watch::Sender<State>) {
        let films = films(room);
        for (film, publication) in &films {
            let size = setup.watched.get(film).copied();
            if publication.is_desired() != size.is_some() {
                publication.set_subscribed(size.is_some());
            }
            if let (Some(size), Some(reader)) = (size, self.readers.get_mut(film))
                && reader.size != size
                && reader.track == publication.sid()
            {
                reader.size = size;
                publication.update_video_dimensions(dimension(size));
            }
        }
        (self.readers)
            .retain(|film, _| films.contains_key(film) && setup.watched.contains_key(film));
        let shown: BTreeSet<Film> = films.into_keys().collect();
        let loud = loud(room);
        state.send_if_modified(|state| {
            let changed = state.shown != shown || state.loud_screens != loud;
            (state.shown, state.loud_screens) = (shown, loud);
            changed
        });
    }

    /// The pictures of a film begin to arrive.
    pub(super) fn arrived(
        &mut self,
        who: UserId,
        publication: &RemoteTrackPublication,
        track: &RemoteVideoTrack,
        setup: &Setup,
    ) {
        let Some(show) = show(publication.source()) else {
            return;
        };
        let film = Film { who, show };
        let Some(&size) = setup.watched.get(&film) else {
            return publication.set_subscribed(false);
        };
        publication.update_video_dimensions(dimension(size));
        let (pictures, track) = (self.pictures.clone(), track.rtc_track());
        let reads = tokio::spawn(async move {
            // It keeps one picture at most and drops the older one.
            let mut frames = NativeVideoStream::new(track);
            while let Some(frame) = futures_util::StreamExt::next(&mut frames).await {
                pictures.put(film, Frame::new(frame.buffer, frame.rotation));
            }
        });
        let reader = Reader {
            track: publication.sid(),
            size,
            task: reads.abort_handle(),
        };
        self.readers.insert(film, reader);
    }
}

/// The films there are, without those that rest.
fn films(room: &Room) -> BTreeMap<Film, RemoteTrackPublication> {
    let mut films = BTreeMap::new();
    for somebody in room.remote_participants().values() {
        let Some(who) = id(somebody.identity().as_str()) else {
            continue;
        };
        for publication in somebody.track_publications().into_values() {
            if publication.kind() != TrackKind::Video {
                continue;
            }
            match show(publication.source()) {
                Some(show) if !publication.is_muted() => {
                    films.insert(Film { who, show }, publication);
                }
                // It is sent to nobody who does not know what it is.
                _ if publication.is_desired() => publication.set_subscribed(false),
                _ => {}
            }
        }
    }
    films
}

/// Whose shared screens have sound.
fn loud(room: &Room) -> BTreeSet<UserId> {
    let people = room.remote_participants().into_values();
    let sends = |publication: RemoteTrackPublication| {
        publication.source() == TrackSource::ScreenshareAudio && !publication.is_muted()
    };
    let loud = people.filter(|person| person.track_publications().into_values().any(sends));
    loud.filter_map(|person| id(person.identity().as_str()))
        .collect()
}

const fn show(source: TrackSource) -> Option<Show> {
    match source {
        TrackSource::Screenshare => Some(Show::Screen),
        TrackSource::Camera => Some(Show::Camera),
        _ => None,
    }
}

/// The call server picks what it sends by this.
const fn dimension(size: Size) -> TrackDimension {
    match size {
        Size::Small => TrackDimension(640, 360),
        Size::Large => TrackDimension(2560, 1600),
    }
}

const fn now(wanted: bool) -> Showing {
    if wanted {
        Showing::Starting
    } else {
        Showing::Off
    }
}

/// `turn` is what this is about, if anything is shown.
fn tell(state: &watch::Sender<State>, show: Show, turn: Option<u32>, how: Showing) {
    state.send_if_modified(|state| {
        let place = match show {
            Show::Screen => (&mut state.screen_turn, &mut state.screen),
            Show::Camera => (&mut state.camera_turn, &mut state.camera),
        };
        let now = (turn.unwrap_or(*place.0), how);
        let changed = (*place.0, *place.1) != now;
        (*place.0, *place.1) = now;
        changed
    });
}

/// How something is sent.
trait Sent {
    /// Whether it is mostly text, which is packed in another way.
    fn is_text(&self) -> bool;
    fn options(&self) -> TrackPublishOptions;
}

impl Sent for Share {
    fn is_text(&self) -> bool {
        self.style == screen::Style::Text
    }

    /// Where the graphics card packs, it is H.264, which every device unpacks: it has the time for
    /// every pixel of every picture. Half the size goes beside it for small tiles and for whoever
    /// has a weak connection. Otherwise text is packed by AV1, which keeps letters sharp and has
    /// the time for it at this rate; whoever has a weak connection gets fewer pictures of it, not
    /// smaller ones. Video is VP8 then, the fastest.
    fn options(&self) -> TrackPublishOptions {
        let rate = self.style.rate();
        let on_card = TrackPublishOptions {
            video_codec: VideoCodec::H264,
            simulcast_layers: Some(vec![VideoPreset::new(1280, 720, 900_000, 30.)]),
            ..options(self.style.most(), rate)
        };
        let options = match self.style {
            screen::Style::Text if screen::on_card() => TrackPublishOptions {
                degradation_preference: Some(DegradationPreference::MaintainResolution),
                ..on_card
            },
            screen::Style::Video if screen::on_card() => TrackPublishOptions {
                degradation_preference: Some(DegradationPreference::Balanced),
                ..on_card
            },
            screen::Style::Text => TrackPublishOptions {
                video_codec: VideoCodec::AV1,
                simulcast: false,
                scalability_mode: Some("L1T3".to_owned()),
                degradation_preference: Some(DegradationPreference::MaintainResolution),
                ..options(self.style.most(), rate)
            },
            screen::Style::Video => TrackPublishOptions {
                simulcast_layers: Some(vec![VideoPreset::new(960, 540, 600_000, 15.)]),
                degradation_preference: Some(DegradationPreference::Balanced),
                ..options(self.style.most(), rate)
            },
        };
        TrackPublishOptions {
            source: TrackSource::Screenshare,
            ..options
        }
    }
}

impl Sent for Camera {
    fn is_text(&self) -> bool {
        false
    }

    /// In several sizes, so that a grid of nine takes the small one.
    fn options(&self) -> TrackPublishOptions {
        TrackPublishOptions {
            source: TrackSource::Camera,
            ..options(1_700_000, 30)
        }
    }
}

fn options(max_bitrate: u64, rate: u32) -> TrackPublishOptions {
    TrackPublishOptions {
        video_codec: VideoCodec::VP8,
        video_encoding: Some(VideoEncoding {
            max_bitrate,
            max_framerate: f64::from(rate),
        }),
        simulcast: true,
        ..TrackPublishOptions::default()
    }
}

struct Sending {
    to: LocalParticipant,
    name: String,
    text: bool,
    options: TrackPublishOptions,
    feed: Arc<Feed>,
    news: mpsc::UnboundedSender<News>,
}

impl Sending {
    fn tell(&self, how: Showing) {
        // Without anyone who listens the call is over.
        let _ = self.news.send((self.feed.clone(), how));
    }

    /// Sends from the first picture to the last one, or until `over` is closed.
    async fn run(
        self,
        mut ended: watch::Receiver<Option<NotShown>>,
        mut over: oneshot::Receiver<()>,
    ) {
        let mut size = self.feed.size.subscribe();
        let first = async {
            let known = size.wait_for(Option::is_some).await.ok()?;
            *known
        };
        let (width, height) = tokio::select! {
            biased;
            _ = &mut over => return,
            why = why(&mut ended) => return self.tell(Showing::Failed(why)),
            Some(size) = first => size,
        };
        let source = NativeVideoSource::new(VideoResolution { width, height }, self.text);
        self.feed.send_to(source.clone());
        let source = RtcVideoSource::Native(source);
        let track = LocalVideoTrack::create_video_track(&self.name, source);
        let mut options = self.options.clone();
        for small in options.simulcast_layers.iter_mut().flatten() {
            half(small, (width, height));
        }
        // Not given up half way: the call server would keep something that nobody sends.
        let sent = self.to.publish_track(LocalTrack::Video(track), options);
        if Box::pin(sent).await.is_err() {
            self.feed.stop();
            return self.tell(Showing::Failed(NotShown::Unsent));
        }
        if !self.feed.is_stopped() {
            self.tell(Showing::On);
        }
        tokio::select! {
            biased;
            _ = &mut over => {}
            why = why(&mut ended) => self.tell(Showing::Failed(why)),
        }
        take_out(&self.to, &self.name).await;
    }
}

/// Makes the small size beside a film exactly half of it. Any other share cuts off the edges of
/// every size, until all of them have whole pixels.
fn half(small: &mut VideoPreset, (width, height): (u32, u32)) {
    (small.width, small.height) = (width / 2, height / 2);
}

/// Takes what was sent as `name` out of the call.
async fn take_out(from: &LocalParticipant, name: &str) {
    // By its name: a connection that came back gave it a new number.
    for (sid, sent) in from.track_publications() {
        if sent.name() == name {
            // Without a connection the call server took it out already.
            let _ = from.unpublish_track(&sid).await;
        }
    }
}

/// Waits until there are no more pictures.
async fn why(ended: &mut watch::Receiver<Option<NotShown>>) -> NotShown {
    match ended.wait_for(Option::is_some).await {
        Ok(why) => why.unwrap_or(NotShown::Gone),
        Err(_) => NotShown::Gone,
    }
}

#[cfg(test)]
mod tests;
