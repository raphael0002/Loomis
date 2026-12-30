//! The screens and cameras of a call as this window shows them: the newest picture of each that is
//! in sight, unpacked beside the drawing. What nobody looks at is not sent here at all.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

use domain::{Show, UserId};
use gpui_kit::{Context, RenderImage, Task, Window};
use image::{Frame, RgbaImage, imageops::crop_imm};
use voice::{Film, Picture, Pictures, Size};

use super::super::Workspace;
use crate::scale::px;

/// A page that was not drawn for so long is not looked at: the clock of the call draws it every
/// second.
const SEEN: Duration = Duration::from_millis(2500);
/// Wider than this in pixels, and the small size looks washed out.
const SMALL: u32 = 720;
/// The window is drawn for new pictures at most this often: a film of 60 pictures a second loses
/// none, and those of many cameras come together.
const TOGETHER: Duration = Duration::from_millis(12);

/// The newest picture of a film.
#[derive(Clone)]
pub(super) struct Shot {
    pub(super) image: Arc<RenderImage>,
}

impl Shot {
    pub(super) fn new(picture: Picture) -> Option<Self> {
        let image = RgbaImage::from_raw(picture.wide, picture.high, picture.pixels)?;
        Some(Self::of(image))
    }

    fn of(image: RgbaImage) -> Self {
        Self {
            image: Arc::new(RenderImage::new(vec![Frame::new(image)])),
        }
    }

    /// The middle of `picture` in the shape of `room`: only what is drawn whole gets round corners.
    fn middle(picture: Picture, room: (u32, u32)) -> Option<Self> {
        let image = RgbaImage::from_raw(picture.wide, picture.high, picture.pixels)?;
        let (wide, high) = shaped(image.dimensions(), room);
        let (left, top) = ((image.width() - wide) / 2, (image.height() - high) / 2);
        Some(Self::of(crop_imm(&image, left, top, wide, high).to_image()))
    }
}

/// The largest part of `size` that has the shape of `room`.
fn shaped((wide, high): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let (w, h) = (u64::from(wide), u64::from(high));
    let (rw, rh) = (u64::from(room.0.max(1)), u64::from(room.1.max(1)));
    let least = |side: u64, most: u32| u32::try_from(side).unwrap_or(most).clamp(1, most);
    if w * rh > h * rw {
        (least(h * rw / rh, wide), high)
    } else {
        (wide, least(w * rh / rw, high))
    }
}

/// The room for a camera whose picture covers all of `room`: they are as wide as 16:9 at most. A
/// picture has even sides, so it is made for the next even room.
fn covering((wide, high): (u32, u32)) -> (u32, u32) {
    let (wide, high) = (wide.next_multiple_of(2), high.next_multiple_of(2));
    (
        wide.max((high * 16).div_ceil(9)),
        high.max((wide * 3).div_ceil(4)),
    )
}

/// A frame as it is shown; without a room as large as it came.
pub(super) fn shot(film: Film, frame: &voice::Frame, room: Option<(u32, u32)>) -> Option<Shot> {
    match (film.show, room) {
        (Show::Camera, Some(room)) => Shot::middle(frame.picture(Some(covering(room))), room),
        (_, room) => Shot::new(frame.picture(room)),
    }
}

#[derive(Default)]
pub(super) struct Films {
    pub(super) shots: BTreeMap<Film, Shot>,
    /// The room each has on the page, in pixels, and when that was last drawn.
    rooms: BTreeMap<Film, (u32, u32)>,
    drawn: Option<Instant>,
    /// What the small window shows, and its room there.
    small: Option<(Film, (u32, u32))>,
    /// What this person put away.
    pub(super) hidden: BTreeSet<Film>,
    /// Whose screens this person watches in silence.
    pub(super) quiet: BTreeSet<UserId>,
    /// Takes in the pictures of the call.
    follow: Option<Task<()>>,
}

impl Films {
    /// The room `film` has in pixels: on the page, or in the small window when that is all there is.
    pub(super) fn room(&self, film: Film) -> Option<(u32, u32)> {
        let small = self.small.filter(|(shown, _)| *shown == film);
        let small = small.map(|(_, room)| room);
        let page = self.rooms.get(&film).copied();
        let page = page.filter(|_| small.is_none() || self.is_drawn(Instant::now()));
        page.max(small)
    }

    fn is_drawn(&self, now: Instant) -> bool {
        let drawn = self.drawn;
        drawn.is_some_and(|at| now.saturating_duration_since(at) < SEEN)
    }

    /// What is in sight, and how large.
    fn seen(&self, now: Instant) -> impl Iterator<Item = (Film, Size)> {
        let rooms = self.is_drawn(now).then_some(&self.rooms);
        let size = |(film, room): (&Film, &(u32, u32))| {
            let size = if room.0 > SMALL {
                Size::Large
            } else {
                Size::Small
            };
            (*film, size)
        };
        rooms.into_iter().flatten().map(size)
    }
}

/// `room` in design px as the pixels of `window`.
pub(super) fn pixels((width, height): (f32, f32), window: &Window) -> (u32, u32) {
    let side = |side: f32| {
        let side = f32::from(px(side)) * window.scale_factor();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a side of a window"
        )]
        let side = side.ceil().max(2.) as u32;
        side
    };
    (side(width), side(height))
}

impl Workspace {
    /// The films this window wants from the call.
    pub(super) fn watched(&self) -> BTreeMap<Film, Size> {
        let Some(call) = &self.calls.current else {
            return BTreeMap::new();
        };
        let films = &self.calls.films;
        let shown = &call.state.shown;
        let mut watched: BTreeMap<Film, Size> = films.seen(Instant::now()).collect();
        if let Some((film, _)) = films.small {
            watched.entry(film).or_insert(Size::Small);
        }
        if let Some(film) = self.calls.theater.as_ref().map(|theater| theater.film) {
            watched.insert(film, Size::Large);
        }
        watched.retain(|film, _| shown.contains(film) && !films.hidden.contains(film));
        watched
    }

    /// What the small window shows from now on.
    pub(super) fn film_small(&mut self, film: Option<(Film, (u32, u32))>, cx: &mut Context<Self>) {
        if self.calls.films.small != film {
            self.calls.films.small = film;
            self.follow_films(cx);
        }
    }

    /// Asks the call for what is in sight, if that changed.
    pub(super) fn follow_films(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = &self.calls.current {
            let shown = &call.state.shown;
            let films = &mut self.calls.films;
            films.hidden.retain(|film| shown.contains(film));
            (films.quiet).retain(|&who| {
                let show = Show::Screen;
                shown.contains(&Film { who, show })
            });
        }
        let watched = self.watched();
        if self.calls.passed != watched {
            self.pass_setup(cx);
        }
        // Another picture would be there when it is back, but an old one.
        let own = self.own_films();
        self.forget_films(|film| !(watched.contains_key(film) || own(film)), cx);
    }

    /// Which films are of this person, who sees them for as long as they show them.
    fn own_films(&self) -> impl Fn(&Film) -> bool + use<> {
        let (me, own) = (self.engine.model().me(), self.own_shows());
        move |film| film.who == me && own.has(film.show)
    }

    /// Where the page drew its films just now.
    pub(super) fn films_drawn(
        &mut self,
        rooms: BTreeMap<Film, (u32, u32)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let films = &mut self.calls.films;
        let (before, now) = (films.drawn.replace(Instant::now()), Instant::now());
        let known = before.is_some_and(|at| now.saturating_duration_since(at) < SEEN);
        if known && films.rooms == rooms {
            return;
        }
        films.rooms = rooms;
        cx.defer_in(window, |this, _, cx| this.follow_films(cx));
    }

    pub(super) fn follow_pictures(&mut self, pictures: Pictures, cx: &Context<Self>) {
        self.calls.films.follow = Some(cx.spawn(async move |this, cx| {
            loop {
                let begun = Instant::now();
                let came = pictures.next().await;
                let came = this.read_with(cx, |this, _| {
                    let theater = this.calls.theater.as_ref().map(|it| it.film);
                    let came = came.into_iter().map(|(film, frame)| {
                        // In a window of its own it is as large as it came.
                        let room = this.calls.films.room(film);
                        (film, frame, room.filter(|_| theater != Some(film)))
                    });
                    came.collect::<Vec<_>>()
                });
                let Ok(came) = came else { return };
                // One after the other: what comes meanwhile replaces what waits.
                let made = cx.background_executor().spawn(async move {
                    let made = came
                        .into_iter()
                        .filter_map(|(film, frame, room)| Some((film, shot(film, &frame, room)?)));
                    made.collect::<Vec<_>>()
                });
                let made = made.await;
                if this
                    .update(cx, |this, cx| this.films_came(made, cx))
                    .is_err()
                {
                    return;
                }
                let early = TOGETHER.saturating_sub(begun.elapsed());
                if !early.is_zero() {
                    cx.background_executor().timer(early).await;
                }
            }
        }));
    }

    pub(super) fn films_came(&mut self, made: Vec<(Film, Shot)>, cx: &mut Context<Self>) {
        let mut seen = false;
        let (watched, own) = (self.watched(), self.own_films());
        // It may have ended or been put away while its picture was made.
        let made = (made.into_iter()).filter(|(film, _)| watched.contains_key(film) || own(film));
        for (film, shot) in made {
            if let Some(theater) = &self.calls.theater
                && theater.film == film
            {
                theater.show(shot.clone(), cx);
            }
            seen |= self.calls.films.room(film).is_some();
            // Each picture is a texture of its own, which stays until it is given back.
            if let Some(old) = self.calls.films.shots.insert(film, shot) {
                cx.drop_image(old.image, None);
            }
        }
        if seen {
            cx.notify();
        }
    }

    /// Gives back the pictures of films that are over or out of sight.
    pub(super) fn forget_films(&mut self, over: impl Fn(&Film) -> bool, cx: &mut Context<Self>) {
        let shots = &mut self.calls.films.shots;
        let gone: Vec<Film> = shots.keys().filter(|film| over(film)).copied().collect();
        for film in gone {
            if let Some(shot) = shots.remove(&film) {
                cx.drop_image(shot.image, None);
            }
        }
    }

    /// Whose screens are not to be heard: put away, or watched in silence.
    pub(super) fn quiet_screens(&self) -> BTreeSet<UserId> {
        let films = &self.calls.films;
        let away = films.hidden.iter().filter(|film| film.show == Show::Screen);
        let away = away.map(|film| film.who);
        away.chain(films.quiet.iter().copied()).collect()
    }

    /// Turns the sound of somebody's screen off, only here, or on again.
    pub(super) fn quiet_screen(&mut self, who: UserId, cx: &mut Context<Self>) {
        let quiet = &mut self.calls.films.quiet;
        if !quiet.remove(&who) {
            quiet.insert(who);
        }
        self.pass_setup(cx);
    }

    /// Puts a film away, so that it is not sent here, or takes it out again.
    pub(super) fn hide_film(&mut self, film: Film, cx: &mut Context<Self>) {
        let hidden = &mut self.calls.films.hidden;
        if !hidden.remove(&film) {
            hidden.insert(film);
            let open = self.calls.theater.take_if(|open| open.film == film);
            if let Some(open) = open {
                open.close(cx);
            }
        }
        // Its sound goes with it, also while it is out of sight.
        self.pass_setup(cx);
        self.follow_films(cx);
    }
}

#[cfg(test)]
mod tests;
