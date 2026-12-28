//! The screens and windows of this computer.
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use livekit::webrtc::{
    desktop_capturer::{
        CaptureError, CaptureSource, DesktopCaptureSourceType, DesktopCapturer,
        DesktopCapturerOptions, DesktopFrame,
    },
    native::yuv_helper,
    video_frame::I420Buffer,
};
use tokio::sync::mpsc::{self, UnboundedReceiver};

use super::{Feed, Frame, NotShown, Picture, fit};

/// How large the small pictures are from which one is chosen.
const SMALL: (u32, u32) = (640, 360);
/// A smaller window has nothing to show.
const LEAST: (u32, u32) = (120, 60);
/// Some windows need a moment until they give a picture, and some never give one.
const SMALL_LIMIT: Duration = Duration::from_millis(400);
/// Longer without any picture means that the computer does not let Loomis have it.
const FIRST_LIMIT: Duration = Duration::from_secs(5);
/// How long nothing is asked for while there is nothing.
const PAUSE: Duration = Duration::from_millis(20);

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
    /// Every letter can be read; full HD, 15 pictures a second.
    #[default]
    Text,
    /// Movement is even; 720p, 30 pictures a second.
    Video,
}

impl Style {
    pub(crate) const fn size(self) -> (u32, u32) {
        match self {
            Self::Text => (1920, 1080),
            Self::Video => (1280, 720),
        }
    }

    pub(crate) const fn rate(self) -> u32 {
        match self {
            Self::Text => 15,
            Self::Video => 30,
        }
    }
}

/// What can be shared: the screens at once by name and again with a picture, then the windows. Those
/// of Loomis are not among them.
pub fn offers() -> UnboundedReceiver<Offer> {
    let (to, offers) = mpsc::unbounded_channel();
    let thread = thread::Builder::new().name("screens".to_owned());
    // Without a thread the channel is closed: there is nothing to share.
    let _ = thread.spawn(move || {
        let found: Vec<_> = [Kind::Screen, Kind::Window]
            .into_iter()
            .flat_map(|kind| list(kind).into_iter().map(move |found| (kind, found)))
            .collect();
        let offer = |kind, found: &CaptureSource, picture| Offer {
            source: Source {
                kind,
                id: found.id(),
            },
            title: found.title(),
            picture,
        };
        for (kind, found) in found.iter().filter(|(kind, _)| *kind == Kind::Screen) {
            if to.send(offer(*kind, found, None)).is_err() {
                return;
            }
        }
        for (kind, found) in found {
            let Some(picture) = small(kind, &found) else {
                continue;
            };
            if to.send(offer(kind, &found, Some(picture))).is_err() {
                return;
            }
        }
    });
    offers
}

fn capturer(kind: Kind) -> Option<DesktopCapturer> {
    let mut options = DesktopCapturerOptions::new(match kind {
        Kind::Screen => DesktopCaptureSourceType::Screen,
        Kind::Window => DesktopCaptureSourceType::Window,
    });
    options.set_include_cursor(true);
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(false);
    DesktopCapturer::new(options)
}

fn list(kind: Kind) -> Vec<CaptureSource> {
    let mut found = capturer(kind).map_or_else(Vec::new, |capturer| capturer.get_source_list());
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
    let mut capturer = capturer(kind)?;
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
    let (to, turn) = (feed.clone(), feed.begin());
    let thread = thread::Builder::new().name("screen".to_owned());
    let started = thread.spawn(move || {
        let why = run(source, style, &to, turn);
        if to.is_turn(turn) {
            to.fail(why);
        }
    });
    if started.is_err() {
        feed.fail(NotShown::Refused);
    }
}

fn run(source: Source, style: Style, feed: &Arc<Feed>, turn: u32) -> NotShown {
    let there = list(source.kind);
    let Some(found) = there.into_iter().find(|found| found.id() == source.id) else {
        return NotShown::Gone;
    };
    let Some(mut capturer) = capturer(source.kind) else {
        return NotShown::Refused;
    };
    let (over, came) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (to, gone, seen) = (feed.clone(), over.clone(), came.clone());
    capturer.start_capture(Some(found), move |frame| match frame {
        Ok(frame) => {
            if let Some(picture) = pack(&frame, style.size()).filter(|_| to.is_turn(turn)) {
                seen.store(true, Ordering::Release);
                to.give(picture);
            }
        }
        Err(CaptureError::Permanent) => gone.store(true, Ordering::Release),
        // A window that is hidden for now, or a screen that changes its size.
        Err(CaptureError::Temporary) => {}
    });
    let step = Duration::from_secs(1) / style.rate();
    let begun = Instant::now();
    while feed.is_turn(turn) {
        let next = Instant::now() + step;
        capturer.capture_frame();
        if over.load(Ordering::Acquire) {
            return NotShown::Gone;
        }
        if !came.load(Ordering::Acquire) && begun.elapsed() > FIRST_LIMIT {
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
