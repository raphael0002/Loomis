//! The cameras of this computer. All of it happens on one thread that stays: on Windows the library
//! ties the cameras to the thread that asked for them first.
use std::{
    cmp::Reverse,
    sync::{
        Arc, LazyLock,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::Duration,
};

use livekit::webrtc::{native::yuv_helper, video_frame::I420Buffer};
use nokhwa::{
    Camera, NokhwaError,
    utils::{
        ApiBackend, CameraFormat, CameraInfo, FrameFormat, RequestedFormat, RequestedFormatType,
    },
};

use super::{Feed, NotShown, fit};
use crate::Device;

/// The size and speed a camera is asked for.
const SIZE: (u32, u32) = (1280, 720);
const RATE: u32 = 30;
/// Slower than this looks broken.
const SMOOTH: u32 = 15;
/// Slow ones take a few seconds until the first picture. One that never comes is not waited for: the
/// library would, without end.
const FIRST_LIMIT: Duration = Duration::from_secs(10);
/// To name the cameras takes far less, unless one that hangs holds everything up.
const LIST_LIMIT: Duration = Duration::from_secs(5);
/// The kinds of pictures understood here, the cheapest first.
const KINDS: [FrameFormat; 3] = [FrameFormat::NV12, FrameFormat::YUYV, FrameFormat::MJPEG];

enum Job {
    List(Sender<Vec<Device>>),
    /// Runs a camera, by its id or the first one, instead of the one before.
    Run(Option<String>, Arc<Feed>),
}

static JOBS: LazyLock<Option<Sender<Job>>> = LazyLock::new(|| {
    let (jobs, wanted) = mpsc::channel();
    let thread = thread::Builder::new().name("cameras".to_owned());
    thread.spawn(move || work(&wanted)).ok().map(|_| jobs)
});

fn ask(job: Job) -> bool {
    (JOBS.as_ref()).is_some_and(|jobs| jobs.send(job).is_ok())
}

/// The cameras there are. It turns none on, but takes a moment.
pub fn cameras() -> Vec<Device> {
    let (to, list) = mpsc::channel();
    if ask(Job::List(to)) {
        list.recv_timeout(LIST_LIMIT).unwrap_or_default()
    } else {
        Vec::new()
    }
}

/// Lets `feed` have the pictures of a camera until it is stopped.
pub(crate) fn start(camera: Option<String>, feed: &Arc<Feed>) {
    if !ask(Job::Run(camera, feed.clone())) {
        feed.fail(NotShown::Refused);
    } else if nokhwa::nokhwa_check() {
        limit(feed, FIRST_LIMIT);
    }
}

/// Gives up on `feed` if it has no picture after `wait`.
fn limit(feed: &Arc<Feed>, wait: Duration) {
    let feed = Arc::downgrade(feed);
    // Without the thread it is waited for.
    let _ = thread::Builder::new()
        .name("camera-limit".to_owned())
        .spawn(move || {
            thread::sleep(wait);
            if let Some(feed) = feed.upgrade()
                && feed.size.borrow().is_none()
            {
                feed.fail(NotShown::Refused);
            }
        });
}

fn work(jobs: &Receiver<Job>) {
    let mut running: Option<Running> = None;
    loop {
        let job = if running.is_some() {
            match jobs.try_recv() {
                Ok(job) => Some(job),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        } else {
            match jobs.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            }
        };
        match job {
            Some(Job::List(to)) => {
                // Nobody may wait for it any more.
                let _ = to.send(list());
            }
            Some(Job::Run(wanted, feed)) => {
                if let Some(before) = &running {
                    before.feed.stop();
                }
                running = Running::start(running.take(), wanted.as_deref(), feed);
            }
            None => {}
        }
        if running.as_mut().is_some_and(|camera| !camera.next()) {
            running = None;
        }
    }
}

fn list() -> Vec<Device> {
    let cameras = nokhwa::query(ApiBackend::Auto).unwrap_or_default();
    let device = |camera: &CameraInfo| Device {
        id: id(camera),
        name: camera.human_name(),
    };
    cameras.iter().map(device).collect()
}

/// The place in the list changes when one is unplugged; this does not.
fn id(camera: &CameraInfo) -> String {
    let own = camera.misc();
    if own.is_empty() {
        camera.human_name()
    } else {
        own
    }
}

/// A camera that is on.
struct Running {
    id: String,
    camera: Camera,
    feed: Arc<Feed>,
}

impl Running {
    /// Turns a camera on, or leaves it on if it was: a preview goes over into the call.
    fn start(before: Option<Self>, wanted: Option<&str>, feed: Arc<Feed>) -> Option<Self> {
        if feed.is_stopped() {
            return None;
        }
        if !nokhwa::nokhwa_check() {
            if !allowed() {
                feed.fail(NotShown::Refused);
                return None;
            }
            // Not while the person was asked.
            limit(&feed, FIRST_LIMIT);
        }
        let cameras = nokhwa::query(ApiBackend::Auto).unwrap_or_default();
        let named = cameras.iter().find(|camera| Some(&*id(camera)) == wanted);
        let Some(found) = named.or_else(|| cameras.first()) else {
            feed.fail(NotShown::Gone);
            return None;
        };
        let id = id(found);
        if let Some(before) = before
            && before.id == id
        {
            return Some(Self { feed, ..before });
        }
        if let Ok(camera) = open(found) {
            return Some(Self { id, camera, feed });
        }
        feed.fail(NotShown::Refused);
        None
    }

    /// Takes the next picture; `false` when it is over.
    fn next(&mut self) -> bool {
        let Ok(frame) = self.camera.frame() else {
            // Another program that has it is only noticed at the first picture.
            let shown = self.feed.size.borrow().is_some();
            self.feed.fail(if shown {
                NotShown::Gone
            } else {
                NotShown::Refused
            });
            return false;
        };
        let size = frame.resolution();
        let size = (size.width(), size.height());
        // A camera now and then sends half a picture; the next one is whole.
        let Some(picture) = unpack(frame.buffer(), frame.source_frame_format(), size) else {
            return !self.feed.is_stopped();
        };
        self.feed.give(picture)
    }
}

/// Asks this person, as macOS wants it.
fn allowed() -> bool {
    let (to, answer) = mpsc::channel();
    nokhwa::nokhwa_initialize(move |allowed| {
        let _ = to.send(allowed);
    });
    answer.recv().unwrap_or(false)
}

fn open(camera: &CameraInfo) -> Result<Camera, NokhwaError> {
    let any = RequestedFormat::with_formats(RequestedFormatType::AbsoluteHighestFrameRate, &KINDS);
    let mut camera = Camera::new(camera.index().clone(), any)?;
    if let Some(best) = best(&camera.compatible_camera_formats()?) {
        let best = RequestedFormat::with_formats(RequestedFormatType::Exact(best), &KINDS);
        // Windows keeps the size of a camera that other programs may use too: it is scaled then.
        let _ = camera.set_camera_requset(best);
    }
    camera.open_stream()?;
    Ok(camera)
}

/// Of what a camera can do, what suits a call.
fn best(formats: &[CameraFormat]) -> Option<CameraFormat> {
    let suits = |format: &&CameraFormat| {
        let size = format.resolution();
        let kind = KINDS.iter().position(|kind| *kind == format.format());
        (
            Reverse(format.frame_rate() >= SMOOTH),
            (size.width() * size.height()).abs_diff(SIZE.0 * SIZE.1),
            format.frame_rate().abs_diff(RATE),
            kind,
        )
    };
    let known = formats
        .iter()
        .filter(|format| KINDS.contains(&format.format()));
    known.min_by_key(suits).copied()
}

/// What a camera sent as the picture the call takes, not larger than [`SIZE`].
fn unpack(sent: &[u8], kind: FrameFormat, (wide, high): (u32, u32)) -> Option<I420Buffer> {
    let pixels = wide as usize * high as usize;
    let mut picture = I420Buffer::new(wide, high);
    let (of_y, of_u, of_v) = picture.strides();
    let (y, u, v) = picture.data_mut();
    let (across, down) = (wide.cast_signed(), high.cast_signed());
    match kind {
        FrameFormat::NV12 => {
            let (bright, colour) = sent.get(..pixels * 3 / 2)?.split_at(pixels);
            yuv_helper::nv12_to_i420(
                bright, wide, colour, wide, y, of_y, u, of_u, v, of_v, across, down,
            );
        }
        FrameFormat::YUYV => {
            let rows = sent.get(..pixels * 2)?.chunks_exact(wide as usize * 2);
            for (at, row) in rows.enumerate() {
                let pairs = row.as_chunks::<4>().0;
                let bright = y[at * of_y as usize..].as_chunks_mut::<2>().0;
                for (to, &[one, _, two, _]) in bright.iter_mut().zip(pairs) {
                    *to = [one, two];
                }
                // Colours are kept for every other row.
                if at % 2 == 0 {
                    let us = u[at / 2 * of_u as usize..].iter_mut();
                    let vs = v[at / 2 * of_v as usize..].iter_mut();
                    for (to, &[_, blue, _, red]) in us.zip(vs).zip(pairs) {
                        (*to.0, *to.1) = (blue, red);
                    }
                }
            }
        }
        FrameFormat::MJPEG => {
            let jpeg = image::ImageFormat::Jpeg;
            let whole = image::load_from_memory_with_format(sent, jpeg).ok()?;
            let whole = whole.into_rgba8();
            if whole.dimensions() != (wide, high) {
                return None;
            }
            yuv_helper::abgr_to_i420(&whole, wide * 4, y, of_y, u, of_u, v, of_v, across, down);
        }
        FrameFormat::GRAY | FrameFormat::RAWRGB | FrameFormat::RAWBGR => return None,
    }
    let (fits_wide, fits_high) = fit((wide, high), SIZE);
    if (fits_wide, fits_high) == (wide, high) {
        return Some(picture);
    }
    Some(picture.scale(fits_wide.cast_signed(), fits_high.cast_signed()))
}

#[cfg(test)]
mod tests;
