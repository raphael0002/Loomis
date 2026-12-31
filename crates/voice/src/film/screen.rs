//! The screens and windows of this computer.
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use livekit::webrtc::gpu_capturer::GpuCapturer;
use livekit::webrtc::{
    desktop_capturer::{
        CaptureError, CaptureSource, DesktopCaptureSourceType, DesktopCapturer,
        DesktopCapturerOptions, DesktopFrame,
    },
    native::yuv_helper,
    video_frame::I420Buffer,
};
use tokio::sync::mpsc::{self, UnboundedReceiver};

#[cfg(windows)]
use super::Shared;
use super::{Feed, Frame, NotShown, Picture, fit};

/// How large the small pictures are from which one is chosen.
const SMALL: (u32, u32) = (640, 360);
/// A smaller window has nothing to show.
const LEAST: (u32, u32) = (120, 60);
/// Some windows need a moment until they give a picture, and some never give one.
const SMALL_LIMIT: Duration = Duration::from_millis(400);
/// Longer without any picture means that the computer does not let Loomis have it.
const FIRST_LIMIT: Duration = Duration::from_secs(5);
/// How many are looked at at a time for the small pictures.
const EYES: usize = 4;
/// Who has given no small picture after this long is listed without one.
const SLOW: Duration = Duration::from_millis(1500);
/// How long nothing is asked for while there is nothing.
const PAUSE: Duration = Duration::from_millis(20);
/// On a screen where nothing moves the last picture is sent again so often: it gets sharper each
/// time, and whoever comes in has one at once.
#[cfg(windows)]
const AGAIN: Duration = Duration::from_millis(100);
/// After this long without a first picture the way it is captured is taken for stuck.
#[cfg(windows)]
const STUCK: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Screen,
    Window,
}

/// A screen or a window, as long as it is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Source {
    pub kind: Kind,
    pub id: u64,
}

/// Something that can be shared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub source: Source,
    /// Empty for most screens.
    pub title: String,
    /// What it shows now.
    pub picture: Option<Picture>,
}

/// What a shared screen is to be good at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Style {
    /// Every letter can be read: up to 2560 x 1600, up to 30 pictures a second.
    #[default]
    Text,
    /// Movement is even: up to 1920 x 1200, up to 60 pictures a second.
    Video,
}

impl Style {
    pub(crate) const fn size(self) -> (u32, u32) {
        match self {
            // As they are on most computers: made smaller, letters lose their edges.
            Self::Text => (2560, 1600),
            Self::Video => (1920, 1200),
        }
    }

    /// How many capturers take turns; one is enough where the graphics card may help and keeps the
    /// pictures. On Windows each waits some 50 ms for it to hand over a large one, however fast the computer is; what a
    /// Mac has comes by itself.
    fn eyes(self, card: bool) -> u32 {
        match self {
            _ if !cfg!(windows) || (card && on_card()) => 1,
            Self::Text => 2,
            Self::Video => 3,
        }
    }

    /// Bits a second at most; what the connection does not carry is not sent.
    pub(crate) fn most(self) -> u64 {
        match (self, on_card()) {
            (Self::Text, false) => 6_000_000,
            (Self::Text, true) | (Self::Video, false) => 8_000_000,
            (Self::Video, true) => 12_000_000,
        }
    }

    pub(crate) const fn rate(self) -> u32 {
        match self {
            Self::Text => 30,
            Self::Video => 60,
        }
    }
}

/// Whether pictures stay on the graphics card from the screen to the packed video, which costs the
/// processor next to nothing.
#[cfg(windows)]
pub(crate) fn on_card() -> bool {
    GpuCapturer::is_supported()
}

/// Capturing and packing a Mac's screen is left to the system either way.
#[cfg(not(windows))]
pub(crate) const fn on_card() -> bool {
    false
}

/// What can be shared: the screens at once by name, then all of it as soon as its picture is there.
/// Those of Loomis are not among them.
pub fn offers() -> UnboundedReceiver<Offer> {
    let (to, offers) = mpsc::unbounded_channel();
    let thread = thread::Builder::new().name("screens".to_owned());
    // Without a thread the channel is closed: there is nothing to share.
    let _ = thread.spawn(move || {
        let found: Vec<_> = [Kind::Screen, Kind::Window]
            .into_iter()
            .flat_map(|kind| list(kind).into_iter().map(move |found| (kind, found)))
            .collect();
        let offer = |at: usize, picture| {
            let (kind, found) = &found[at];
            Offer {
                source: Source {
                    kind: *kind,
                    id: found.id(),
                },
                title: found.title(),
                picture,
            }
        };
        let screens = found.iter().filter(|(kind, _)| *kind == Kind::Screen);
        for at in 0..screens.count() {
            if to.send(offer(at, None)).is_err() {
                return;
            }
        }
        let look = |(kind, found): &(Kind, CaptureSource)| small(*kind, found);
        look_at(found.clone(), look, SLOW, |at, seen| match seen {
            Seen::Nothing => true,
            Seen::Picture(picture) => to.send(offer(at, Some(picture))).is_ok(),
            Seen::Slow => to.send(offer(at, None)).is_ok(),
        });
    });
    offers
}

/// What became of looking at one of them.
enum Seen<T> {
    Picture(T),
    /// There is nothing to see in it.
    Nothing,
    /// It has not answered yet; its picture may still come.
    Slow,
}

/// Looks at all of `found`, several at a time, and tells `then` of each by its place, until that is
/// `false`. A program that does not answer keeps its own picture back and nobody else's: after
/// `slow` it is told of without one, and after twice that nobody waits any more.
fn look_at<S: Send + Sync + 'static, T: Send + 'static>(
    found: Vec<S>,
    look: impl Fn(&S) -> Option<T> + Copy + Send + 'static,
    slow: Duration,
    mut then: impl FnMut(usize, Seen<T>) -> bool,
) {
    let mut waits: BTreeSet<usize> = (0..found.len()).collect();
    let (found, next) = (Arc::new(found), Arc::new(AtomicUsize::new(0)));
    let (to, seen) = std::sync::mpsc::channel();
    for _ in 0..EYES.min(found.len()) {
        let (found, next, to) = (found.clone(), next.clone(), to.clone());
        // One that could not begin leaves its work to the others.
        let _ = thread::Builder::new()
            .name("screen".to_owned())
            .spawn(move || {
                loop {
                    let at = next.fetch_add(1, Ordering::AcqRel);
                    let Some(one) = found.get(at) else {
                        return;
                    };
                    if to.send((at, look(one))).is_err() {
                        return;
                    }
                }
            });
    }
    drop(to);
    let begun = Instant::now();
    for limit in [slow, slow * 2] {
        while !waits.is_empty() {
            let left = limit.saturating_sub(begun.elapsed());
            let Ok((at, picture)) = seen.recv_timeout(left) else {
                break;
            };
            waits.remove(&at);
            if !then(at, picture.map_or(Seen::Nothing, Seen::Picture)) {
                return;
            }
        }
        if limit == slow && !waits.iter().all(|&at| then(at, Seen::Slow)) {
            return;
        }
    }
}

/// Something to capture with. With `card` the graphics card helps on Windows, which is faster and
/// smoother; but a driver or a service that is stuck then holds it up, for minutes at times.
fn capturer(kind: Kind, card: bool) -> Option<DesktopCapturer> {
    let mut options = DesktopCapturerOptions::new(match kind {
        Kind::Screen => DesktopCaptureSourceType::Screen,
        Kind::Window => DesktopCaptureSourceType::Window,
    });
    options.set_include_cursor(true);
    options.set_gpu(card);
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(false);
    DesktopCapturer::new(options)
}

fn list(kind: Kind) -> Vec<CaptureSource> {
    let mut found =
        capturer(kind, false).map_or_else(Vec::new, |capturer| capturer.get_source_list());
    // One without a name cannot be told from others.
    found.retain(|found| kind == Kind::Screen || !found.title().trim().is_empty());
    found
}

fn seen(frame: &DesktopFrame) -> bool {
    let side = |side: i32| u32::try_from(side).unwrap_or(0);
    is_seen(side(frame.width()), side(frame.height()), frame.data())
}

/// Programs keep windows that nobody sees: a few pixels, or a clear sheet over the whole screen.
fn is_seen(wide: u32, high: u32, pixels: &[u8]) -> bool {
    wide >= LEAST.0 && high >= LEAST.1 && pixels.iter().any(|&part| part != 0)
}

fn small(kind: Kind, found: &CaptureSource) -> Option<Picture> {
    // There can be many windows: a small picture of each is not worth opening the card for.
    let mut capturer = capturer(kind, false)?;
    let (came, over) = (Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    let (to, gone) = (came.clone(), over.clone());
    capturer.start_capture(Some(found.clone()), move |frame| match frame {
        Ok(frame) if kind == Kind::Window && !seen(&frame) => gone.store(true, Ordering::Release),
        Ok(frame) => {
            let picture = pack(&frame, SMALL).map(|small| Frame::own(small, false).picture(None));
            *to.lock().unwrap_or_else(PoisonError::into_inner) = picture;
        }
        Err(CaptureError::Permanent) => gone.store(true, Ordering::Release),
        Err(CaptureError::Temporary) => {}
    });
    // The whole screen always gives a picture, only not at once.
    let limit = match kind {
        Kind::Screen => FIRST_LIMIT,
        Kind::Window => SMALL_LIMIT,
    };
    let begun = Instant::now();
    while begun.elapsed() < limit && !over.load(Ordering::Acquire) {
        capturer.capture_frame();
        let came = came.lock().unwrap_or_else(PoisonError::into_inner).take();
        if came.is_some() {
            return came;
        }
        thread::sleep(PAUSE);
    }
    None
}

/// Lets `feed` have the pictures of a screen or window until it is stopped, or until another one
/// is started for it.
pub(crate) fn start(source: Source, style: Style, feed: &Arc<Feed>) {
    let take = Take::new(feed.clone(), feed.begin());
    // Asking for the first time takes a moment, and nobody who asks for a screen waits here.
    let first = take.clone();
    let thread = thread::Builder::new().name("screens".to_owned());
    let started = thread.spawn(move || look(source, style, &first));
    if started.is_err() {
        feed.fail(NotShown::Refused);
    }
}

/// Lets `take` see it the best way. When nothing comes of that for a while, something in Windows is
/// stuck, and another one goes on without what can get stuck.
#[cfg(windows)]
fn look(source: Source, style: Style, take: &Arc<Take>) {
    let seeing = take.clone();
    let thread = thread::Builder::new().name("screen".to_owned());
    let started = thread.spawn(move || {
        if !on_card() {
            open_eyes(source, style, &seeing, true);
        } else if let Some(why) = follow(source, style, &seeing) {
            seeing.fail(why);
        } else if let Some(other) = seeing.hand_over(false) {
            open_eyes(source, style, &other, false);
        }
    });
    if (started.is_err() || take.is_stuck(STUCK))
        && let Some(other) = take.hand_over(true)
    {
        open_eyes(source, style, &other, false);
    }
}

#[cfg(not(windows))]
fn look(source: Source, style: Style, take: &Arc<Take>) {
    open_eyes(source, style, take, true);
}

fn open_eyes(source: Source, style: Style, take: &Arc<Take>, card: bool) {
    for eye in 0..style.eyes(card) {
        let seeing = take.clone();
        let thread = thread::Builder::new().name("screen".to_owned());
        let started = thread.spawn(move || {
            let why = run(source, style, &seeing, eye, card);
            // The others only help.
            if eye == 0 || why == NotShown::Gone {
                seeing.fail(why);
            }
        });
        if started.is_err() && eye == 0 {
            take.fail(NotShown::Refused);
        }
    }
}

/// Follows a screen or window on the graphics card, until it is over; `None` when that does not
/// begin, or not again, which leaves the other way.
#[cfg(windows)]
fn follow(source: Source, style: Style, take: &Take) -> Option<NotShown> {
    let mut tries = Tries::default();
    loop {
        if !list(source.kind)
            .iter()
            .any(|found| found.id() == source.id)
        {
            return Some(NotShown::Gone);
        }
        let is_window = source.kind == Kind::Window;
        let capturer = GpuCapturer::new(is_window, source.id, style.size(), style.rate())?;
        match watch(capturer, style, take) {
            // It began, and no picture came.
            Some(NotShown::Refused) => return None,
            Some(why) => return Some(why),
            None => {}
        }
        // The graphics card began anew, or the screen has another size: what is shared is still
        // there, and whoever watches must not lose it for that.
        if !tries.again(Instant::now()) {
            return None;
        }
        thread::sleep(PAUSE * 10);
    }
}

/// Gives what `capturer` sees; `None` when it broke down.
#[cfg(windows)]
fn watch(mut capturer: GpuCapturer, style: Style, take: &Take) -> Option<NotShown> {
    let step = Duration::from_secs(1) / style.rate();
    let wait = u32::try_from(AGAIN.as_millis()).unwrap_or(u32::MAX);
    let begun = Instant::now();
    let mut last: Option<(Shared, i64, Instant)> = None;
    let mut pace = Pace::new(step, begun);
    while take.goes_on() {
        if let Some(picture) = capturer.next(wait) {
            let buffer = Shared::from(picture.buffer);
            take.give_next(buffer.clone(), picture.timestamp_us);
            last = Some((buffer, picture.timestamp_us, Instant::now()));
        } else if capturer.is_over() {
            return None;
        } else if let Some((buffer, at, since)) = &last {
            let later = i64::try_from(since.elapsed().as_micros()).unwrap_or(0);
            take.give_next(buffer.clone(), at + later);
        } else if begun.elapsed() > FIRST_LIMIT {
            return Some(NotShown::Refused);
        }
        thread::sleep(pace.rest(Instant::now()));
    }
    Some(NotShown::Gone)
}

/// How often something that broke down begins again: a few times in a short while.
#[cfg(windows)]
#[derive(Default)]
struct Tries(Vec<Instant>);

#[cfg(windows)]
impl Tries {
    const MOST: usize = 5;
    const WHILE: Duration = Duration::from_secs(30);

    fn again(&mut self, now: Instant) -> bool {
        self.0
            .retain(|&at| now.saturating_duration_since(at) < Self::WHILE);
        self.0.push(now);
        self.0.len() <= Self::MOST
    }
}

/// Spreads pictures evenly: a screen can have many more than are sent.
#[cfg(windows)]
struct Pace {
    step: Duration,
    due: Instant,
}

#[cfg(windows)]
impl Pace {
    const fn new(step: Duration, now: Instant) -> Self {
        Self { step, due: now }
    }

    /// How long to look away after a picture that was given at `now`. A little less than until the
    /// next is due, so that one which comes on time is not missed.
    fn rest(&mut self, now: Instant) -> Duration {
        self.due += self.step;
        // After a break it begins again, instead of making up for what nobody saw.
        if self.due < now {
            self.due = now + self.step;
        }
        self.due.saturating_duration_since(now + self.step / 8)
    }
}

/// One screen or window on its way into a feed.
struct Take {
    feed: Arc<Feed>,
    turn: u32,
    /// Counts the pictures that were asked for.
    asked: AtomicU32,
    /// The newest one that was given.
    given: Mutex<u32>,
}

impl Take {
    fn new(feed: Arc<Feed>, turn: u32) -> Arc<Self> {
        Arc::new(Self {
            feed,
            turn,
            asked: AtomicU32::new(0),
            given: Mutex::new(0),
        })
    }

    /// Another one that goes on in its place, unless it is over or something else is shared. One
    /// that is taken for `stuck` keeps its place if a picture came after all.
    #[cfg(windows)]
    fn hand_over(&self, stuck: bool) -> Option<Arc<Self>> {
        let given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        if stuck && *given > 0 {
            return None;
        }
        let turn = self.feed.hand_over(self.turn)?;
        Some(Self::new(self.feed.clone(), turn))
    }

    /// Waits for its first picture; true if none came within `limit` and it is still wanted.
    #[cfg(windows)]
    fn is_stuck(&self, limit: Duration) -> bool {
        let begun = Instant::now();
        while self.goes_on() && !self.has_begun() {
            if begun.elapsed() > limit {
                return true;
            }
            thread::sleep(PAUSE);
        }
        false
    }

    fn goes_on(&self) -> bool {
        self.feed.is_turn(self.turn)
    }

    /// Gives the picture that was asked for as `number`, unless a newer one was faster.
    fn give(&self, number: u32, picture: I420Buffer) {
        let mut given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        if number > *given && self.goes_on() {
            *given = number;
            self.feed.give(picture);
        }
    }

    /// Gives the next picture of those that come by themselves, seen at `at` of a clock of its own.
    #[cfg(windows)]
    fn give_next(&self, picture: Shared, at: i64) {
        let mut given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        if self.goes_on() {
            *given += 1;
            self.feed.give_at(picture, at);
        }
    }

    /// There will be no more pictures; nobody is told once another one goes on.
    fn fail(&self, why: NotShown) {
        let _given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        if self.goes_on() {
            self.feed.fail(why);
        }
    }

    fn has_begun(&self) -> bool {
        *self.given.lock().unwrap_or_else(PoisonError::into_inner) > 0
    }
}

fn run(source: Source, style: Style, take: &Arc<Take>, eye: u32, card: bool) -> NotShown {
    let there = list(source.kind);
    let Some(found) = there.into_iter().find(|found| found.id() == source.id) else {
        return NotShown::Gone;
    };
    let Some(mut capturer) = capturer(source.kind, card) else {
        return NotShown::Refused;
    };
    let (over, number) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU32::new(0)),
    );
    let (to, gone, asked) = (take.clone(), over.clone(), number.clone());
    capturer.start_capture(Some(found), move |frame| match frame {
        Ok(frame) => {
            let number = asked.load(Ordering::Acquire);
            if let Some(picture) = pack(&frame, style.size()) {
                to.give(number, picture);
            }
        }
        Err(CaptureError::Permanent) => gone.store(true, Ordering::Release),
        // A window that is hidden for now, or a screen that changes its size.
        Err(CaptureError::Temporary) => {}
    });
    let step = Duration::from_secs(1) / style.rate();
    let begun = Instant::now();
    thread::sleep(step * eye);
    while take.goes_on() {
        let next = Instant::now() + step * style.eyes(card);
        number.store(
            take.asked.fetch_add(1, Ordering::AcqRel) + 1,
            Ordering::Release,
        );
        capturer.capture_frame();
        if over.load(Ordering::Acquire) {
            // A screen that was listed a moment ago is not gone: the computer keeps it back.
            let refused = source.kind == Kind::Screen && !take.has_begun();
            return if refused {
                NotShown::Refused
            } else {
                NotShown::Gone
            };
        }
        if !take.has_begun() && begun.elapsed() > FIRST_LIMIT {
            return NotShown::Refused;
        }
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    NotShown::Gone
}

/// What was captured as the picture the call takes, small enough for `room`.
fn pack(frame: &DesktopFrame, room: (u32, u32)) -> Option<I420Buffer> {
    let wide = u32::try_from(frame.width()).ok()?;
    let high = u32::try_from(frame.height()).ok()?;
    pack_pixels(frame.data(), frame.stride(), (wide, high), room)
}

fn pack_pixels(
    pixels: &[u8],
    stride: u32,
    (wide, high): (u32, u32),
    room: (u32, u32),
) -> Option<I420Buffer> {
    if wide == 0 || high == 0 || stride < wide * 4 || pixels.len() < (stride * high) as usize {
        return None;
    }
    let mut picture = I420Buffer::new(wide, high);
    let (of_y, of_u, of_v) = picture.strides();
    let (y, u, v) = picture.data_mut();
    yuv_helper::argb_to_i420(
        pixels,
        stride,
        y,
        of_y,
        u,
        of_u,
        v,
        of_v,
        wide.cast_signed(),
        high.cast_signed(),
    );
    let (fits_wide, fits_high) = fit((wide, high), room);
    if (fits_wide, fits_high) == (wide, high) {
        return Some(picture);
    }
    Some(picture.scale(fits_wide.cast_signed(), fits_high.cast_signed()))
}

#[cfg(test)]
mod tests;
