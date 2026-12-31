//! Pictures of a call: the screens and cameras of its people, and those this computer sends. Only the
//! newest picture of each waits to be shown; whatever came before it is dropped.
use std::{
    collections::BTreeMap,
    mem,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use domain::{Show, UserId};
use livekit::webrtc::{
    native::yuv_helper,
    video_frame::{BoxVideoBuffer, I420Buffer, VideoBuffer, VideoFrame, VideoRotation},
    video_source::native::NativeVideoSource,
};
use tokio::sync::{Notify, watch};

pub(crate) mod camera;
pub(crate) mod screen;
pub(crate) mod sound;

/// Who shares a screen looks at it anyway: what they see of it in the call changes less often than
/// what the others get.
const OWN_SCREEN: Duration = Duration::from_millis(66);

/// Something that one person shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Film {
    pub who: UserId,
    pub show: Show,
}

/// How large a film is wanted: small ones cost everyone less.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Small,
    Large,
}

/// How something this person shows stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Showing {
    #[default]
    Off,
    Starting,
    On,
    Failed(NotShown),
}

/// Why something is not shown any more, or never was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotShown {
    /// The window was closed, or the screen or the camera unplugged.
    Gone,
    /// The computer does not let Loomis have it, or another program uses it.
    Refused,
    /// The call server did not take it.
    Unsent,
}

/// The pixels of one picture: blue, green, red and alpha, a byte each, row by row.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub wide: u32,
    pub high: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({} x {})", self.wide, self.high)
    }
}

/// A picture as it was made, which can be on the graphics card. It is sent and shown at once.
#[derive(Clone)]
pub(crate) struct Shared(Arc<dyn VideoBuffer>);

impl AsRef<dyn VideoBuffer> for Shared {
    fn as_ref(&self) -> &(dyn VideoBuffer + 'static) {
        &*self.0
    }
}

impl From<BoxVideoBuffer> for Shared {
    fn from(buffer: BoxVideoBuffer) -> Self {
        Self(buffer.into())
    }
}

impl From<I420Buffer> for Shared {
    fn from(buffer: I420Buffer) -> Self {
        Self(Arc::new(buffer))
    }
}

/// A picture as it came, not unpacked yet: that is only done for those that are shown.
pub struct Frame {
    buffer: Shared,
    /// Phones send the picture as their camera is built in, and how to turn it.
    turned: VideoRotation,
    /// People know themselves from the mirror.
    mirrored: bool,
}

impl Frame {
    pub(crate) fn new(buffer: BoxVideoBuffer, turned: VideoRotation) -> Self {
        Self {
            buffer: buffer.into(),
            turned,
            mirrored: false,
        }
    }

    pub(crate) fn own(buffer: impl Into<Shared>, mirrored: bool) -> Self {
        Self {
            buffer: buffer.into(),
            turned: VideoRotation::VideoRotation0,
            mirrored,
        }
    }

    /// One colour, as a test shows it.
    #[cfg(feature = "test-support")]
    pub fn plain(wide: u32, high: u32, bright: u8) -> Self {
        let mut buffer = I420Buffer::new_black(wide, high);
        buffer.data_mut().0.fill(bright);
        Self::own(buffer, false)
    }

    /// Its pixels, made smaller to fit into `room` if that is given. Takes a few milliseconds.
    pub fn picture(&self, room: Option<(u32, u32)>) -> Picture {
        let mut buffer = self.buffer.as_ref().to_i420();
        let size = (buffer.width(), buffer.height());
        let lies = matches!(
            self.turned,
            VideoRotation::VideoRotation90 | VideoRotation::VideoRotation270
        );
        let room = room.map(|(wide, high)| if lies { (high, wide) } else { (wide, high) });
        let (wide, high) = room.map_or(size, |room| fit(size, room));
        if (wide, high) != size {
            buffer = buffer.scale(wide.cast_signed(), high.cast_signed());
        }
        let stride = wide * 4;
        let mut pixels = vec![0; stride as usize * high as usize];
        let ((y, u, v), (of_y, of_u, of_v)) = (buffer.data(), buffer.strides());
        yuv_helper::i420_to_argb(
            y,
            of_y,
            u,
            of_u,
            v,
            of_v,
            &mut pixels,
            stride,
            wide.cast_signed(),
            high.cast_signed(),
        );
        if self.mirrored {
            for row in pixels.chunks_mut(stride as usize) {
                row.as_chunks_mut::<4>().0.reverse();
            }
        }
        let picture = Picture { wide, high, pixels };
        match self.turned {
            VideoRotation::VideoRotation0 => picture,
            VideoRotation::VideoRotation90 => picture.turned(),
            VideoRotation::VideoRotation180 => picture.turned().turned(),
            VideoRotation::VideoRotation270 => picture.turned().turned().turned(),
        }
    }
}

impl Picture {
    /// A quarter to the right.
    fn turned(&self) -> Self {
        let from = self.pixels.as_chunks::<4>().0;
        let wide = self.wide as usize;
        let columns = (0..wide).flat_map(|x| from.iter().skip(x).step_by(wide).rev());
        Self {
            wide: self.high,
            high: self.wide,
            pixels: columns.flatten().copied().collect(),
        }
    }
}

/// How large a picture of `size` is that fits into `room`: never larger than it was, and with even
/// sides, which the packing needs.
pub(crate) fn fit((wide, high): (u32, u32), (most_wide, most_high): (u32, u32)) -> (u32, u32) {
    let (w, h) = (u64::from(wide.max(1)), u64::from(high.max(1)));
    let (mw, mh) = (u64::from(most_wide), u64::from(most_high));
    let (w, h) = if w <= mw && h <= mh {
        (w, h)
    } else if w * mh > h * mw {
        (mw, h * mw / w)
    } else {
        (w * mh / h, mh)
    };
    let even = |side: u64| u32::try_from(side & !1).unwrap_or(u32::MAX - 1).max(2);
    (even(w), even(h))
}

/// The newest picture of each film, until somebody takes it.
#[derive(Clone, Default)]
pub struct Pictures {
    latest: Arc<Mutex<BTreeMap<Film, Frame>>>,
    news: Arc<Notify>,
}

impl Pictures {
    /// Takes the place of one that nobody took.
    pub fn put(&self, film: Film, frame: Frame) {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        latest.insert(film, frame);
        drop(latest);
        self.news.notify_one();
    }

    /// Waits for pictures and takes them. For one reader.
    pub async fn next(&self) -> BTreeMap<Film, Frame> {
        loop {
            let taken = {
                let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
                mem::take(&mut *latest)
            };
            if !taken.is_empty() {
                return taken;
            }
            self.news.notified().await;
        }
    }
}

/// Where a screen or camera of this computer leaves its pictures. It ends with the first `false`.
pub(crate) struct Feed {
    stopped: AtomicBool,
    /// Counts what filled it: another screen takes over from the one before.
    turn: AtomicU32,
    /// Sends them into the call, once that takes them.
    to: OnceLock<NativeVideoSource>,
    /// Shows this person what they send: themselves as in a mirror, a screen as it is.
    mirror: Option<(Film, Pictures)>,
    mirrored: Mutex<Option<Instant>>,
    /// How large the first picture was.
    pub(crate) size: watch::Sender<Option<(u32, u32)>>,
    ended: watch::Sender<Option<NotShown>>,
}

impl Feed {
    pub(crate) fn new(
        mirror: Option<(Film, Pictures)>,
    ) -> (Arc<Self>, watch::Receiver<Option<NotShown>>) {
        let (ended, told) = watch::channel(None);
        let feed = Self {
            stopped: AtomicBool::new(false),
            turn: AtomicU32::new(0),
            to: OnceLock::new(),
            mirror,
            mirrored: Mutex::default(),
            size: watch::Sender::new(None),
            ended,
        };
        (Arc::new(feed), told)
    }

    pub(crate) fn send_to(&self, source: NativeVideoSource) {
        // There is one source for each feed.
        let _ = self.to.set(source);
    }

    /// The next one that fills it begins; the one before is over.
    pub(crate) fn begin(&self) -> u32 {
        self.turn.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Lets another one go on for the one that began as `turn`, if that still fills it.
    #[cfg(windows)]
    pub(crate) fn hand_over(&self, turn: u32) -> Option<u32> {
        let next = turn + 1;
        let taken = (self.turn).compare_exchange(turn, next, Ordering::AcqRel, Ordering::Acquire);
        (taken.is_ok() && !self.is_stopped()).then_some(next)
    }

    /// Whether the one that began as `turn` still fills it.
    pub(crate) fn is_turn(&self, turn: u32) -> bool {
        !self.is_stopped() && self.turn.load(Ordering::Acquire) == turn
    }

    /// Whether to go on.
    pub(crate) fn give(&self, buffer: impl Into<Shared>) -> bool {
        self.give_at(buffer.into(), 0)
    }

    /// Gives a picture that was seen at `at` microseconds of a clock of its own, which makes it
    /// move as evenly for the others; 0 for now.
    pub(crate) fn give_at(&self, buffer: Shared, at: i64) -> bool {
        if self.is_stopped() {
            return false;
        }
        let size = (buffer.as_ref().width(), buffer.as_ref().height());
        self.size.send_if_modified(|known| {
            let first = known.is_none();
            known.get_or_insert(size);
            first
        });
        let mut frame = VideoFrame::new(VideoRotation::VideoRotation0, buffer);
        frame.timestamp_us = at;
        if let Some(to) = self.to.get() {
            to.capture_frame(&frame);
        }
        if let Some((film, pictures)) = &self.mirror
            && self.shows_own(film.show)
        {
            let mirrored = film.show == Show::Camera;
            pictures.put(*film, Frame::own(frame.buffer, mirrored));
        }
        true
    }

    /// Whether the next picture is one that this person sees of their own.
    fn shows_own(&self, show: Show) -> bool {
        let mut last = self.mirrored.lock().unwrap_or_else(PoisonError::into_inner);
        let shows = show == Show::Camera || last.is_none_or(|last| last.elapsed() >= OWN_SCREEN);
        if shows {
            *last = Some(Instant::now());
        }
        shows
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Nothing is sent from now on.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    /// There will be no more pictures; whoever stopped it is not told.
    pub(crate) fn fail(&self, why: NotShown) {
        if !self.stopped.swap(true, Ordering::AcqRel) {
            self.ended.send_replace(Some(why));
        }
    }
}

/// A running camera that only this person sees. Dropping it turns it off.
pub struct Preview {
    feed: Arc<Feed>,
    pictures: Pictures,
    ended: watch::Receiver<Option<NotShown>>,
}

impl Preview {
    /// `camera` by its id; `None` takes the first one. The pictures are those of `film`.
    pub fn start(film: Film, camera: Option<String>) -> Self {
        let pictures = Pictures::default();
        let (feed, ended) = Feed::new(Some((film, pictures.clone())));
        camera::start(camera, &feed);
        Self {
            feed,
            pictures,
            ended,
        }
    }

    pub fn pictures(&self) -> Pictures {
        self.pictures.clone()
    }

    /// Says when and why it ended by itself.
    pub fn ended(&self) -> watch::Receiver<Option<NotShown>> {
        self.ended.clone()
    }

    /// A preview that a test plays.
    #[cfg(feature = "test-support")]
    pub fn played() -> (Self, watch::Sender<Option<NotShown>>) {
        let (feed, _) = Feed::new(None);
        let (ends, ended) = watch::channel(None);
        let preview = Self {
            feed,
            pictures: Pictures::default(),
            ended,
        };
        (preview, ends)
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.feed.stop();
    }
}

#[cfg(test)]
mod tests;
